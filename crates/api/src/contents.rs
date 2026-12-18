//! `rest:repos` contents and `rest:branches`' one-branch read (F372, `design/SHARED.md`, "Surfaces, tiers, and
//! oracles"): `GET /repos/{o}/{r}/contents/{path}`, `GET .../readme`, `GET .../branches/{branch}`, and the file writes
//! `PUT` and `DELETE .../contents/{path}`, in GHES 3.22's `content-file`, `content-directory`, `content-symlink`,
//! `content-submodule`, `branch-with-protection` and `file-commit` shapes. A path's entry and bytes are the git cache's
//! (`/ui/contents`, `/ui/readme`); the ref and the branch rule come from the fold. A file write is the git cache's tree
//! and commit in one quarantine (`/objects` with `commit`), committed as `rest:git`'s object write and then a ref
//! update whose old value is the tip the write was built on.

use graftyard_git::refs::{ObjectId, RefName};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::git_objects::{Writer, base64_lines, signature};
use crate::rest::js_path;
use crate::ui::url_path;
use crate::view::Repo;
use crate::wire::Reply;

pub const DOC: &str = "rest/repos/contents#get-repository-content";
pub const README_DOC: &str = "rest/repos/contents#get-a-repository-readme";
pub const PUT_DOC: &str = "rest/repos/contents#create-or-update-file-contents";
pub const DELETE_DOC: &str = "rest/repos/contents#delete-a-file";
pub const BRANCH_DOC: &str = "rest/branches/branches#get-a-branch";

/// One path as the git cache answers it (`containers/git/server/ui.go`, `contentEntry`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Entry {
    #[serde(rename = "type")]
    pub kind: String,
    pub path: String,
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mode: String,
    #[serde(default, with = "graftyard_git::pack::b64_opt")]
    pub content: Option<Vec<u8>>,
    #[serde(default)]
    pub large: bool,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

/// The ref a read names (`?ref=`, else the default branch) and the commit it resolves to on the fold.
pub fn at(r: &Repo<'_>, query: &str) -> Option<(String, ObjectId)> {
    let named = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == "ref")
        .map(|(_, v)| crate::rest::unpercent(v));
    let name = named.unwrap_or_else(|| default_branch(r));
    let sha = crate::rest::resolve(r, &name)?;
    Some((name, sha))
}

/// The default branch's short name, as `GET /repos/{o}/{r}` names it: a repository with no settings row has `main`
/// (`crate::repos::defaults`).
fn default_branch(r: &Repo<'_>) -> String {
    let s = r.settings().unwrap_or_else(|| crate::repos::defaults(r.at.owner_id, None));
    let full = s.default_branch.display();
    full.strip_prefix("refs/heads/").unwrap_or(&full).to_owned()
}

/// One entry's object: `type`, `size`, `name`, `path`, `sha`, and its URLs at `reference`.
fn item(r: &Repo<'_>, reference: &str, e: &Entry, kind: &str) -> Value {
    let (o, n) = (&r.at.owner, &r.at.name);
    let api = format!("{}/repos/{o}/{n}", r.host.api());
    let (path, at) = (url_path(&e.path), js_path(reference));
    let url = format!("{api}/contents/{path}?ref={at}");
    let (git, html, download) = match kind {
        "dir" => (
            Some(format!("{api}/git/trees/{}", e.sha)),
            Some(format!("{}/{o}/{n}/tree/{at}/{path}", r.host.web())),
            None,
        ),
        // A submodule's repository is not this host's, so GHES gives it no git or web URL [doc: "Get repository
        // content", submodules].
        "submodule" => (None, None, None),
        _ => (
            Some(format!("{api}/git/blobs/{}", e.sha)),
            Some(format!("{}/{o}/{n}/blob/{at}/{path}", r.host.web())),
            Some(format!("{}/{at}/{path}", r.host.raw(o, n))),
        ),
    };
    let name = e.path.rsplit('/').next().unwrap_or_default();
    json!({
        "type": kind, "size": if kind == "dir" { 0 } else { e.size }, "name": name, "path": e.path, "sha": e.sha,
        "url": url, "git_url": git, "html_url": html, "download_url": download,
        "_links": { "self": url, "git": git, "html": html },
    })
}

/// A file's object with its bytes, base64 in GitHub's 60-character lines.
fn file(r: &Repo<'_>, reference: &str, e: &Entry, bytes: &[u8]) -> Value {
    let mut v = item(r, reference, e, "file");
    v["content"] = json!(base64_lines(bytes));
    v["encoding"] = json!("base64");
    v
}

/// A file over 1 MB under the default media type [doc: GHES 3.22 REST, "Get repository content": "Between 1-100 MB:
/// Only the `raw` or `object` custom media types are supported"; the 403 and its text are api.github.com's].
fn too_large(doc: &str) -> Reply {
    Reply::error(
        403,
        "This API returns blobs up to 1 MB in size. The requested blob is too large to fetch via the API, but you can \
         use the Git Data API to request blobs up to 100 MB in size.",
        doc,
    )
}

/// `GET contents/{path}` at `reference` from the git cache's entry: a file, a directory's list, a symlink, or a
/// submodule.
pub fn get(r: &Repo<'_>, reference: &str, e: &Entry) -> Reply {
    match e.kind.as_str() {
        "dir" => {
            let list: Vec<Value> = e.entries.iter().map(|x| item(r, reference, x, &x.kind)).collect();
            Reply::json(200, Value::Array(list))
        }
        "submodule" => {
            let mut v = item(r, reference, e, "submodule");
            v["submodule_git_url"] = json!(e.url);
            Reply::json(200, v)
        }
        "symlink" => {
            let mut v = item(r, reference, e, "symlink");
            v["target"] = json!(e.target);
            Reply::json(200, v)
        }
        _ if e.large => too_large(DOC),
        _ => Reply::json(200, file(r, reference, e, e.content.as_deref().unwrap_or_default())),
    }
}

/// `GET readme` at `reference` from the git cache's `/ui/readme` answer (`name`, `path`, `sha`, `size`, `text`).
pub fn readme(r: &Repo<'_>, reference: &str, x: &Value) -> Reply {
    let e = Entry {
        kind: "file".into(),
        path: x["path"].as_str().unwrap_or_default().to_owned(),
        sha: x["sha"].as_str().unwrap_or_default().to_owned(),
        size: x["size"].as_u64().unwrap_or_default(),
        ..Entry::default()
    };
    Reply::json(200, file(r, reference, &e, x["text"].as_str().unwrap_or_default().as_bytes()))
}

/// `GET branches/{branch}` with its tip commit's raw object: `branch-with-protection`, its `commit` as `GET
/// commits/{ref}` renders it and its `protection` from the branch rules that match it.
pub fn branch(r: &Repo<'_>, name: &str, sha: ObjectId, raw: &[u8]) -> Reply {
    let commit = crate::rest::get_commit(r, sha, raw);
    if commit.status != 200 {
        return commit;
    }
    let (o, n) = (&r.at.owner, &r.at.name);
    let full = RefName::parse(format!("refs/heads/{name}").as_bytes()).ok();
    let rules = full.map(|f| r.protections(&f)).unwrap_or_default();
    let contexts: Vec<&str> =
        rules.iter().filter_map(|p| p.checks.as_ref()).flat_map(|c| c.checks.iter().map(|(name, _)| &**name)).collect();
    let level = match () {
        _ if contexts.is_empty() => "off",
        _ if rules.iter().any(|p| p.enforce_admins) => "everyone",
        _ => "non_admins",
    };
    let checks: Vec<Value> = contexts.iter().map(|c| json!({ "context": c, "app_id": null })).collect();
    let api = format!("{}/repos/{o}/{n}/branches/{}", r.host.api(), js_path(name));
    Reply::json(
        200,
        json!({
            "name": name, "commit": commit.value(),
            "_links": { "self": api, "html": format!("{}/{o}/{n}/tree/{}", r.host.web(), js_path(name)) },
            "protected": !rules.is_empty(),
            "protection": {
                "enabled": !rules.is_empty(),
                "required_status_checks": { "enforcement_level": level, "contexts": contexts, "checks": checks },
            },
            "protection_url": format!("{api}/protection"),
        }),
    )
}

/// A planned file write: the branch it moves, the tip it was built on, and the git cache's job.
#[derive(Clone, Debug, PartialEq)]
pub struct FileWrite {
    pub branch: RefName,
    pub tip: ObjectId,
    pub job: Value,
    /// Whether the path held no file before (`PUT`'s 201).
    pub created: bool,
    /// A `PUT`'s new blob id and size, which its reply's `content` names.
    pub blob: Option<(String, u64)>,
}

/// The branch a write names (`branch`, else the default branch) and its tip; 404 when it does not exist [inference:
/// GitHub answers "Branch {name} not found"].
pub fn write_branch(r: &Repo<'_>, body: &Value, doc: &str) -> Result<(RefName, ObjectId), Reply> {
    let name = match body["branch"].as_str() {
        Some(b) => b.to_owned(),
        None => default_branch(r),
    };
    let full = RefName::parse(format!("refs/heads/{name}").as_bytes())
        .map_err(|_| Reply::error(404, &format!("Branch {name} not found"), doc))?;
    let tip = r.ref_value(&full).ok_or_else(|| Reply::error(404, &format!("Branch {name} not found"), doc))?;
    Ok((full, tip))
}

/// `PUT` or `DELETE contents/{path}`'s job from its body and the entry at the branch's tip (`None` when the path holds
/// nothing). A `PUT` over an existing file needs its blob `sha` (422 when missing, 409 when another), as a `DELETE`
/// always does [doc: GHES 3.22 REST, "Create or update file contents" and "Delete a file"]. The commit's author
/// defaults to its committer, and the committer to the caller.
pub fn plan_write(
    path: &str,
    body: &Value,
    branch: RefName,
    tip: ObjectId,
    existing: Option<&Entry>,
    delete: bool,
    who: &Writer<'_>,
) -> Result<FileWrite, Reply> {
    let doc = if delete { DELETE_DOC } else { PUT_DOC };
    let missing = |f: &str| Reply::error(422, &format!("Invalid request.\n\n\"{f}\" wasn't supplied."), doc);
    let message = body["message"].as_str().ok_or_else(|| missing("message"))?;
    if path.is_empty() || path.split('/').any(|s| s.is_empty() || s == "." || s == "..") {
        return Err(Reply::error(422, "path contains a malformed path component", doc));
    }
    let existing = existing.filter(|e| e.kind != "dir");
    if let Some(e) = existing.filter(|e| e.kind == "submodule") {
        return Err(Reply::error(422, &format!("{} is a submodule", e.path), doc));
    }
    match (existing, body["sha"].as_str()) {
        (None, _) if delete => return Err(Reply::error(404, "Not Found", doc)),
        (Some(_), None) => return Err(missing("sha")),
        (Some(e), Some(s)) if s != e.sha => {
            return Err(Reply::error(409, &format!("{path} does not match {s}"), doc));
        }
        _ => {}
    }
    let mode = existing.map(|e| e.mode.as_str()).filter(|m| *m == "100755").unwrap_or("100644");
    let (entry, blob) = if delete {
        (json!({ "path": path, "mode": mode, "type": "blob", "sha": null }), None)
    } else {
        let content = body["content"].as_str().ok_or_else(|| missing("content"))?;
        let bytes = graftyard_git::pack::b64::decode(&content.replace(['\n', '\r'], ""))
            .ok_or_else(|| Reply::error(422, "content is not valid Base64", doc))?;
        let entry =
            json!({ "path": path, "mode": mode, "type": "blob", "content": graftyard_git::pack::b64::encode(&bytes) });
        (entry, Some((graftyard_git::init::object_id("blob", &bytes).hex(), bytes.len() as u64)))
    };
    let committer = signature(&body["committer"], who, doc)?;
    let author = match &body["author"] {
        Value::Null => committer.clone(),
        a => signature(a, who, doc)?,
    };
    let tail = format!("parent {}\nauthor {author}\ncommitter {committer}\n\n{message}", tip.hex());
    let job = json!({
        "kind": "tree", "base_tree": tip.hex(), "entries": [entry],
        "commit": graftyard_git::pack::b64::encode(tail.as_bytes()),
    });
    Ok(FileWrite { branch, tip, job, created: existing.is_none(), blob })
}

/// What the git cache answered for a file write: the commit, its tree, and the pack of both.
#[derive(Clone, Debug, Deserialize)]
pub struct Written {
    pub oid: String,
    pub tree: String,
    #[serde(with = "graftyard_git::pack::b64_opt", default)]
    pub pack: Option<Vec<u8>>,
}

/// A committed write's `file-commit`: `PUT`'s 201 or 200 with the new file at the branch, or `DELETE`'s 200 with
/// `content: null`.
pub fn written(r: &Repo<'_>, path: &str, w: &FileWrite, out: &Written) -> Reply {
    let Some(sha) = ObjectId::parse_hex(out.oid.as_bytes()) else {
        return Reply::error(500, "Internal Server Error", "rest");
    };
    let raw = w.job["commit"].as_str().and_then(graftyard_git::pack::b64::decode).unwrap_or_default();
    let raw = [format!("tree {}\n", out.tree).into_bytes(), raw].concat();
    let commit = crate::git_objects::commit(r, &sha, &crate::git_objects::Object { kind: "commit".into(), bytes: raw });
    let branch = w.branch.display();
    let content = w.blob.as_ref().map(|(blob, size)| {
        let e =
            Entry { kind: "file".into(), path: path.to_owned(), sha: blob.clone(), size: *size, ..Entry::default() };
        item(r, &branch, &e, "file")
    });
    let status = if w.blob.is_some() && w.created { 201 } else { 200 };
    Reply::json(status, json!({ "content": content, "commit": commit.value() }))
}
