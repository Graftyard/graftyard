//! GHES 3.22's SCIM replies and request bodies for `/scim/v2/enterprises/{enterprise}/Users` (M7-WP14;
//! `workers/edge/src/scim.rs` carries them out). A user is `scim-enterprise-user-response`, a list
//! `scim-enterprise-user-list`, and an error `scim-error`, all `application/scim+json`; a missing user is GitHub's
//! `basic-error` 404, as the description lists it. The SCIM `id` is the account id as a string.
//!
//! Filters are the four attributes GHES's description names (`userName`, `externalId`, `id`, `displayName`) with `eq`,
//! quoted with `"` (Okta, RFC 7644) or `'` (GHES's own examples); anything else is 400 `invalidFilter`. `userName` is
//! matched without case, as SCIM's core schema marks it `caseExact: false`. A `PATCH` takes `add`, `replace` and
//! `remove` (any case, as Entra ID sends `Replace`) on the attributes a row keeps, with or without a `path`; `roles`
//! and the enterprise extension are accepted and ignored (F335).

use graftyard_identity::scim::{ScimEmail, ScimProfile, ScimUser};
use graftyard_types::AccountId;
use graftyard_wire::Host;
use serde_json::{Map, Value, json};

pub const CONTENT_TYPE: &str = "application/scim+json; charset=utf-8";
pub const USER_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
pub const LIST_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
pub const ERROR_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:Error";
pub const DOC: &str = "https://docs.github.com/enterprise-server@3.22/rest/enterprise-admin/scim";
/// `count`'s default, as GHES's description gives it, and the most one page holds [guess: GHES documents none].
pub const PAGE_DEFAULT: usize = 30;
pub const PAGE_MAX: usize = 100;

/// SCIM's error body: `status` an integer, as GHES's `scim-error` types it.
pub fn error(status: u16, detail: &str, scim_type: Option<&str>) -> Value {
    let mut v = json!({ "schemas": [ERROR_SCHEMA], "status": status, "detail": detail, "documentation_url": DOC });
    if let Some(t) = scim_type {
        v["scimType"] = json!(t);
    }
    v
}

/// `scim-enterprise-user-response` for one row.
pub fn user(h: &Host, enterprise: &str, account: AccountId, u: &ScimUser) -> Value {
    let p = &u.profile;
    let id = account.0.0.to_string();
    let mut name = Map::new();
    if let Some(g) = &p.given {
        name.insert("givenName".into(), json!(g));
    }
    if let Some(f) = &p.family {
        name.insert("familyName".into(), json!(f));
    }
    let formatted = [p.given.as_deref(), p.family.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    if !formatted.is_empty() {
        name.insert("formatted".into(), json!(formatted));
    }
    let emails: Vec<Value> =
        p.emails.iter().map(|e| json!({ "value": e.value, "primary": e.primary, "type": "work" })).collect();
    json!({
        "schemas": [USER_SCHEMA],
        "id": id,
        "externalId": p.external_id,
        "userName": p.user_name,
        "displayName": p.display,
        "name": name,
        "emails": emails,
        "active": p.active,
        "meta": {
            "resourceType": "User",
            "created": graftyard_wire::iso(u.created),
            "lastModified": graftyard_wire::iso(u.modified),
            "location": format!("{}/scim/v2/enterprises/{enterprise}/Users/{id}", h.api()),
        },
    })
}

/// `scim-enterprise-user-list`: `rows` are the page, `total` every match.
pub fn list(total: usize, start: usize, rows: Vec<Value>) -> Value {
    json!({
        "schemas": [LIST_SCHEMA],
        "totalResults": total,
        "Resources": rows,
        "startIndex": start,
        "itemsPerPage": rows.len(),
    })
}

/// A filter's attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attr {
    UserName,
    ExternalId,
    Id,
    DisplayName,
}

/// `<attr> eq "<value>"`, the one form GHES takes; `Err` is 400 `invalidFilter`.
pub fn filter(q: &str) -> Result<(Attr, String), String> {
    let bad = || format!("unsupported filter: {q}; only userName, externalId, id or displayName eq \"value\"");
    let q = q.trim();
    let (attr, rest) = q.split_once(char::is_whitespace).ok_or_else(bad)?;
    let (op, value) = rest.trim_start().split_once(char::is_whitespace).ok_or_else(bad)?;
    if !op.eq_ignore_ascii_case("eq") {
        return Err(bad());
    }
    let attr = match attr.to_ascii_lowercase().as_str() {
        "username" => Attr::UserName,
        "externalid" => Attr::ExternalId,
        "id" => Attr::Id,
        "displayname" => Attr::DisplayName,
        _ => return Err(bad()),
    };
    // One quoted string: the quote that opens it closes it, and a backslash escapes the next character.
    let v = value.trim();
    let quote = v.chars().next().filter(|c| matches!(c, '"' | '\'')).ok_or_else(bad)?;
    if v.len() < 2 || !v.ends_with(quote) {
        return Err(bad());
    }
    let (mut out, mut chars) = (String::new(), v[1..v.len() - 1].chars());
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next().ok_or_else(bad)?),
            c if c == quote => return Err(bad()),
            c => out.push(c),
        }
    }
    Ok((attr, out))
}

/// Whether a row matches a parsed filter.
pub fn matches(account: AccountId, u: &ScimUser, (attr, value): &(Attr, String)) -> bool {
    let p = &u.profile;
    match attr {
        Attr::UserName => p.user_name.eq_ignore_ascii_case(value),
        Attr::ExternalId => &*p.external_id == value,
        Attr::Id => account.0.0.to_string() == *value,
        Attr::DisplayName => p.display.as_deref() == Some(value.as_str()),
    }
}

/// `startIndex` (1-based, at least 1) and `count` (at most `PAGE_MAX`), from a list's query values.
pub fn page(start: Option<&str>, count: Option<&str>) -> (usize, usize) {
    let start = start.and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).max(1);
    let count = count.and_then(|s| s.parse::<usize>().ok()).unwrap_or(PAGE_DEFAULT).min(PAGE_MAX);
    (start, count)
}

fn text(v: &Value, field: &str) -> Result<Option<Box<str>>, String> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.trim().into())),
        _ => Err(format!("{field} is not a string")),
    }
}

/// SCIM's booleans, and the `"True"`/`"False"` strings Entra ID sends in a `PATCH`.
fn boolean(v: &Value) -> Result<bool, String> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Ok(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Ok(false),
        _ => Err("active is not a boolean".into()),
    }
}

fn emails(v: &Value) -> Result<Vec<ScimEmail>, String> {
    let Value::Array(a) = v else {
        return if v.is_null() { Ok(Vec::new()) } else { Err("emails is not an array".into()) };
    };
    let mut out = Vec::new();
    for e in a {
        let value = e["value"].as_str().ok_or("an email has no value")?.trim();
        out.push(ScimEmail { value: value.into(), primary: e["primary"].as_bool().unwrap_or(false) });
    }
    if !out.is_empty() && !out.iter().any(|e| e.primary) {
        out[0].primary = true;
    }
    Ok(out)
}

/// A `POST` or `PUT` body: `userName` and `externalId` required, `active` true unless sent, the rest optional.
pub fn profile(b: &Value) -> Result<ScimProfile, String> {
    let need = |field: &str| match &b[field] {
        Value::String(s) if !s.trim().is_empty() => Ok::<Box<str>, String>(s.trim().into()),
        _ => Err(format!("{field} is required")),
    };
    let p = ScimProfile {
        external_id: need("externalId")?,
        user_name: need("userName")?,
        display: text(&b["displayName"], "displayName")?,
        given: text(&b["name"]["givenName"], "name.givenName")?,
        family: text(&b["name"]["familyName"], "name.familyName")?,
        emails: emails(&b["emails"])?,
        active: if b["active"].is_null() { true } else { boolean(&b["active"])? },
    };
    fits(p)
}

fn fits(p: ScimProfile) -> Result<ScimProfile, String> {
    if p.fits() { Ok(p) } else { Err("a value is blank or too long".into()) }
}

/// One attribute set by a `PATCH` operation with a `path`, or by a key of a path-less operation's object.
fn set(p: &mut ScimProfile, path: &str, v: &Value, remove: bool) -> Result<(), String> {
    let key = path.to_ascii_lowercase();
    let opt = |v: &Value, f: &str| if remove { Ok(None) } else { text(v, f) };
    match key.as_str() {
        "active" if !remove => p.active = boolean(v)?,
        "username" if !remove => p.user_name = text(v, path)?.ok_or("userName is required")?,
        "externalid" if !remove => p.external_id = text(v, path)?.ok_or("externalId is required")?,
        "displayname" => p.display = opt(v, path)?,
        "name.givenname" => p.given = opt(v, path)?,
        "name.familyname" => p.family = opt(v, path)?,
        "name" if remove => (p.given, p.family) = (None, None),
        "name" => {
            p.given = text(&v["givenName"], "name.givenName")?.or(p.given.take());
            p.family = text(&v["familyName"], "name.familyName")?.or(p.family.take());
        }
        "emails" if remove => p.emails.clear(),
        "emails" => p.emails = emails(v)?,
        // Okta's and Entra ID's form for the work address: `emails[type eq "work"].value`.
        k if k.starts_with("emails[") && k.ends_with("].value") && !remove => {
            let value = text(v, path)?.ok_or("an email has no value")?;
            match p.emails.iter_mut().find(|e| e.primary) {
                Some(e) => e.value = value,
                None => p.emails.push(ScimEmail { value, primary: true }),
            }
        }
        "roles" => {}
        k if k.starts_with("urn:ietf:params:scim:schemas:extension:") => {}
        _ => return Err(format!("unsupported path: {path}")),
    }
    Ok(())
}

/// A `PATCH` body (`patch-schema`) applied to `was`; `Err` is 400 `invalidPath` or `invalidValue`.
pub fn patch(was: &ScimProfile, b: &Value) -> Result<ScimProfile, String> {
    let ops = b["Operations"].as_array().ok_or("Operations is required")?;
    let mut p = was.clone();
    for o in ops {
        let op = o["op"].as_str().unwrap_or("").to_ascii_lowercase();
        let remove = match op.as_str() {
            "add" | "replace" => false,
            "remove" => true,
            _ => return Err(format!("unsupported op: {}", o["op"])),
        };
        match (o["path"].as_str(), &o["value"]) {
            (Some(path), v) => set(&mut p, path, v, remove)?,
            (None, Value::Object(m)) if !remove => {
                for (k, v) in m {
                    set(&mut p, k, v, false)?;
                }
            }
            _ => return Err("an operation without a path needs an object value".into()),
        }
    }
    fits(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mona() -> ScimProfile {
        profile(&json!({
            "schemas": [USER_SCHEMA], "externalId": "00u1", "userName": "mona@example.com", "active": true,
            "displayName": "Mona Lisa", "name": { "givenName": "Mona", "familyName": "Lisa" },
            "emails": [{ "value": "mona@example.com", "type": "work", "primary": true }],
        }))
        .unwrap()
    }

    #[test]
    fn filters_take_both_quotes_and_refuse_the_rest() {
        assert_eq!(filter(r#"userName eq "mona@example.com""#), Ok((Attr::UserName, "mona@example.com".into())));
        assert_eq!(filter("externalId eq 'E012345'"), Ok((Attr::ExternalId, "E012345".into())));
        assert_eq!(filter(r#"USERNAME EQ "a""#), Ok((Attr::UserName, "a".into())));
        assert_eq!(filter(r#"userName eq "a \"b\"""#), Ok((Attr::UserName, "a \"b\"".into())));
        for bad in [
            r#"userName co "a""#,
            r#"emails eq "a""#,
            "userName eq a",
            r#"userName eq "a" and externalId eq "b""#,
            r#"userName eq "a"" or "1"="1""#,
            "",
        ] {
            assert!(filter(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn user_name_matches_without_case_and_external_id_exactly() {
        let u = ScimUser {
            profile: mona(),
            created: graftyard_types::Timestamp(0),
            modified: graftyard_types::Timestamp(0),
        };
        let a = AccountId(graftyard_types::DbId(42));
        assert!(matches(a, &u, &filter(r#"userName eq "MONA@example.com""#).unwrap()));
        assert!(!matches(a, &u, &filter(r#"externalId eq "00U1""#).unwrap()));
        assert!(matches(a, &u, &filter(r#"id eq "42""#).unwrap()));
    }

    #[test]
    fn okta_and_entra_patches_deactivate_and_change_the_profile() {
        let p = mona();
        // Okta's deactivation: no path, an object value.
        let off = patch(&p, &json!({ "Operations": [{ "op": "replace", "value": { "active": false } }] })).unwrap();
        assert!(!off.active && off.user_name == p.user_name);
        // Entra ID's: a path, `Replace`, and a string boolean.
        let off2 =
            patch(&p, &json!({ "Operations": [{ "op": "Replace", "path": "active", "value": "False" }] })).unwrap();
        assert_eq!(off2, off);
        let renamed = patch(
            &p,
            &json!({ "Operations": [
                { "op": "replace", "path": "name.familyName", "value": "Octocat" },
                { "op": "replace", "path": "emails[type eq \"work\"].value", "value": "m@example.org" },
                { "op": "remove", "path": "displayName" },
                { "op": "add", "path": "roles", "value": [{ "value": "user" }] },
            ] }),
        )
        .unwrap();
        assert_eq!(renamed.family.as_deref(), Some("Octocat"));
        assert_eq!(&*renamed.emails[0].value, "m@example.org");
        assert_eq!(renamed.display, None);
        assert!(patch(&p, &json!({ "Operations": [{ "op": "replace", "path": "title", "value": "x" }] })).is_err());
        assert!(patch(&p, &json!({ "Operations": [{ "op": "move", "path": "active" }] })).is_err());
        assert!(patch(&p, &json!({ "Operations": [{ "op": "remove", "path": "userName" }] })).is_err());
    }

    #[test]
    fn a_body_needs_user_name_and_external_id_and_is_active_unless_it_says_not() {
        assert!(profile(&json!({ "userName": "a" })).is_err());
        assert!(profile(&json!({ "externalId": "a" })).is_err());
        let p = profile(&json!({ "userName": "a", "externalId": "b", "emails": [{ "value": "a@b" }] })).unwrap();
        assert!(p.active && p.emails[0].primary, "the one email becomes primary");
        assert!(!profile(&json!({ "userName": "a", "externalId": "b", "active": false })).unwrap().active);
    }

    #[test]
    fn pages_start_at_one_and_stop_at_the_max() {
        assert_eq!(page(None, None), (1, PAGE_DEFAULT));
        assert_eq!(page(Some("0"), Some("1000")), (1, PAGE_MAX));
        assert_eq!(page(Some("3"), Some("2")), (3, 2));
    }
}
