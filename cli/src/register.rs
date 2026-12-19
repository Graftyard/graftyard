//! `graftyard runners register` (`build/BUILD-PLAN.md`, M8-WP12): a self-hosted `actions/runner` for one repository, or
//! with `--owner-scope` for every repository of its owner, in one step. It draws the runner's RSA-2048 key on this
//! machine, registers its public half as a repository admin through `POST /api/graftyard/v1/repos/{o}/{r}/actions/
//! runners` (`workers/edge/src/actions.rs`, `admin_route`), and writes the `--jitconfig` value `./run.sh --jitconfig
//! "$(cat <file>)"` takes, with the private key in it, to a new 0600 file. The runner is ephemeral: it takes one job,
//! and a second job needs a second registration.

use std::path::Path;

use base64::Engine as _;
use graftyard_actions::runsvc::{self, Urls};
use rsa::RsaPrivateKey;
use rsa::pkcs8::EncodePublicKey as _;
use serde_json::{Value, json};

use crate::config::Res;

/// The `--jitconfig` value from the route's answer: its URLs and runner, with `key`.
pub fn jit_from_answer(answer: &Value, name: &str, key: &RsaPrivateKey) -> Res<String> {
    let field = |k: &str| answer[k].as_str().ok_or_else(|| format!("the registration answered no {k}: {answer}"));
    let server = field("server_url_v2")?.trim_end_matches('/').trim_end_matches("/_services/broker");
    let at = runsvc::runner_of_client(field("client_id")?).ok_or("the registration's client_id is not a runner's")?;
    Ok(runsvc::jit_config(&Urls::new(server), at, name, field("github_url")?, key))
}

pub struct RegisterArgs<'a> {
    pub edge: &'a str,
    /// A repository admin's token (a classic PAT with `repo`, or a fine-grained one with administration write).
    pub token_file: &'a Path,
    /// `owner/name`.
    pub repo: &'a str,
    pub labels: &'a [String],
    pub name: &'a str,
    pub owner_scope: bool,
    pub out: &'a Path,
}

pub fn register(a: &RegisterArgs<'_>) -> Res<()> {
    let token = std::fs::read_to_string(a.token_file).map_err(|e| format!("{}: {e}", a.token_file.display()))?;
    let (o, r) = a.repo.split_once('/').ok_or_else(|| format!("--repo {:?}: owner/name", a.repo))?;
    let key = RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).map_err(|e| format!("RSA keygen: {e}"))?;
    let public = key.to_public_key().to_public_key_der().map_err(|e| format!("SPKI: {e}"))?;
    let mut body = json!({
        "labels": a.labels,
        "key": base64::engine::general_purpose::STANDARD.encode(public.as_bytes()),
        "name": a.name,
    });
    if a.owner_scope {
        body["scope"] = json!("owner");
    }
    let url = format!("{}/api/graftyard/v1/repos/{o}/{r}/actions/runners", a.edge.trim_end_matches('/'));
    let answer: Value = match crate::config::edge()
        .post(&url)
        .set("authorization", &format!("token {}", token.trim()))
        .set("user-agent", "graftyard-cli")
        .send_json(body)
    {
        Ok(r) if r.status() == 201 => r.into_json().map_err(|e| format!("{url}: {e}"))?,
        Ok(r) => return Err(format!("{url}: {} {}", r.status(), r.into_string().unwrap_or_default())),
        Err(ureq::Error::Status(404, _)) => {
            return Err(format!("{url}: 404: the token is not an admin of {} (or the repository is unknown)", a.repo));
        }
        Err(ureq::Error::Status(s, r)) => return Err(format!("{url}: {s} {}", r.into_string().unwrap_or_default())),
        Err(e) => return Err(format!("{url}: {e}")),
    };
    let jit = jit_from_answer(&answer, a.name, &key)?;
    crate::admin::write_secret(a.out, &jit)?;
    println!(
        "registered runner {} ({}) on {}{}: its --jitconfig is in {} (mode 0600); start it with `./run.sh --jitconfig \
         \"$(cat {})\"` in an actions/runner folder. It takes one job.",
        answer["runner"],
        a.name,
        a.repo,
        if a.owner_scope { "'s owner" } else { "" },
        a.out.display(),
        a.out.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use graftyard_actions::RunnerId;
    use graftyard_types::{AccountId, DbId};

    use super::*;

    /// The value the runner takes is the one `jit_config` writes for the runner the route registered: the answer's
    /// client id names it, and `server_url_v2` is the broker under the install's own URL, not a second `_services/`.
    #[test]
    fn the_jitconfig_names_the_registered_runner_from_the_answer() {
        let key = RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).unwrap();
        let at = runsvc::RunnerAt { owner: AccountId(DbId(7_100_003)), shard: 5, runner: RunnerId(DbId(4242)) };
        let urls = Urls::new("https://git.example.com");
        let answer = json!({
            "runner": 4242,
            "client_id": runsvc::client_id(at),
            "server_url_v2": urls.broker(),
            "authorization_url": urls.token(),
            "github_url": "https://git.example.com/acme/tool",
        });
        let jit = jit_from_answer(&answer, "ci-1", &key).unwrap();
        assert_eq!(jit, runsvc::jit_config(&urls, at, "ci-1", "https://git.example.com/acme/tool", &key));
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s).unwrap();
        let files: Value = serde_json::from_slice(&b64(&jit)).unwrap();
        let runner: Value = serde_json::from_slice(&b64(files[".runner"].as_str().unwrap())).unwrap();
        assert_eq!(runner["agentId"], json!(4242));
        assert_eq!(runner["serverUrlV2"], json!(urls.broker()));
        assert!(jit_from_answer(&json!({ "client_id": "nope" }), "x", &key).is_err());
    }
}
