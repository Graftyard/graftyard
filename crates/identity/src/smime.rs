//! F227's S/MIME trust roots on the install's own `Authz` chain (`design/SHARED.md`, "S/MIME roots"; BF-83's S/MIME
//! case). GHES 3.22 verifies an S/MIME commit signature against Debian's `ca-certificates` bundle plus the roots a site
//! admin installs with `ghe-ssl-ca-certificate-install` [doc]; here the git cache's container carries the bundle and
//! the custom roots are rows a site admin writes:
//!
//! - `AuthzOp::AddSmimeRoot` commits one root certificate's DER. The edge parses it first (`Root::parse`), and `decide`
//!   parses it again and refuses a certificate that is not a CA (`basicConstraints` `cA` true), one already expired at
//!   the entry's time, one over `ROOT_MAX` bytes, and a table already holding `ROOTS_MAX` roots (`BadRecord`). Adding a
//!   root already held writes nothing.
//! - `AuthzOp::RemoveSmimeRoot` drops one by its SHA-256; one not held is `NoRecord`.
//!
//! Format 0x12.28; the rows are `PackageRows`' trailing part, so a fold that never held one keeps 0x12.27's bytes.

use std::collections::BTreeMap;

use graftyard_types::{Digest, Timestamp};
use rsa::pkcs8::der::{Decode as _, Header, Reader as _, SliceReader, Tag, TagNumber};
use serde::{Deserialize, Serialize};
use sha2::Digest as _;

/// The most roots an install holds [the lead's ruling, 2026-12-08: GHES names no limit].
pub const ROOTS_MAX: usize = 32;
/// The largest root certificate's DER, in bytes [the lead's ruling: a 4096-bit RSA root is under 2 KB].
pub const ROOT_MAX: usize = 8 * 1024;

/// One root as the table keeps it: its DER, and what the admin route lists of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmimeRoot {
    pub der: Vec<u8>,
    /// The subject's commonName, or empty when it has none; for the list only.
    pub name: Box<str>,
    pub not_after: Timestamp,
    pub added: Timestamp,
}

/// The install's custom S/MIME roots by the SHA-256 of their DER; then F391's deleted repositories by id (format
/// 0x12.30, `crate::authz::DeletedRows`) as a trailing part, so a fold that never held one keeps 0x12.29's bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmimeRows {
    pub roots: BTreeMap<Digest, SmimeRoot>,
    pub more: crate::authz::DeletedRows,
}

crate::compat::tail_serde!(SmimeRows {
    roots: BTreeMap<Digest, SmimeRoot>,
} more: crate::authz::DeletedRows);

/// The events `AddSmimeRoot` and `RemoveSmimeRoot` write, inside `AuthzEvent::SmimeRoot`.
///
/// Wire tags: postcard by position, JSON by name (`crates/git/tests/wire_tags.golden`). Add a variant only at the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SmimeEvent {
    Added { sha256: Digest, root: SmimeRoot },
    Removed { sha256: Digest },
}

impl SmimeRows {
    pub fn write(&mut self, ev: &SmimeEvent) {
        match ev {
            SmimeEvent::Added { sha256, root } => {
                self.roots.insert(*sha256, root.clone());
            }
            SmimeEvent::Removed { sha256 } => {
                self.roots.remove(sha256);
            }
        }
    }

    /// A follower's check of one event against the rows before it: an added root is a CA certificate whose digest
    /// is its key and that fits, and the table stays within `ROOTS_MAX`. `None` when the event is consistent.
    pub fn refusal(&self, ev: &SmimeEvent) -> Option<String> {
        let SmimeEvent::Added { sha256, root } = ev else { return None };
        match Root::parse(&root.der) {
            None => Some("an S/MIME root that is not a CA certificate".into()),
            Some(r) if r.sha256 != *sha256 => Some("an S/MIME root under another digest".into()),
            Some(_) if !self.roots.contains_key(sha256) && self.roots.len() >= ROOTS_MAX => {
                Some(format!("more than {ROOTS_MAX} S/MIME roots"))
            }
            Some(_) => None,
        }
    }

    /// Every root as PEM, in digest order: what the edge passes the git cache.
    pub fn pems(&self) -> Vec<String> {
        self.roots.values().map(|r| pem(&r.der)).collect()
    }
}

/// What a root certificate's DER says, once it parsed as a CA certificate of at most `ROOT_MAX` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub sha256: Digest,
    pub name: Box<str>,
    pub not_after: Timestamp,
}

impl Root {
    /// The certificate in `der` [doc: RFC 5280, 4.1]: `None` unless it is one whole `Certificate`, at most `ROOT_MAX`
    /// bytes, whose `basicConstraints` extension says `cA` true, with a validity `notAfter` this parser reads.
    pub fn parse(der: &[u8]) -> Option<Root> {
        if der.len() > ROOT_MAX {
            return None;
        }
        let tbs = tbs_fields(der)?;
        // [0] version, serialNumber, signature, issuer, validity, subject, subjectPublicKeyInfo, then [1], [2], [3].
        let mut i = usize::from(tbs.first().is_some_and(|(t, _)| *t == context(0)));
        let validity = tbs.get(i + 3)?;
        let subject = tbs.get(i + 4)?;
        i += 6;
        let ext = tbs[i..].iter().find(|(t, _)| *t == context(3))?;
        if validity.0 != Tag::Sequence || subject.0 != Tag::Sequence || !is_ca(ext.1)? {
            return None;
        }
        let not_after = not_after(validity.1)?;
        let mut h = sha2::Sha256::new();
        h.update(der);
        Some(Root { sha256: Digest(h.finalize().into()), name: common_name(subject.1).unwrap_or_default(), not_after })
    }
}

/// The DER of a PEM `CERTIFICATE`, or of bare base64.
pub fn der_of(text: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let body = match text.find(BEGIN) {
        Some(i) => {
            let rest = &text[i + BEGIN.len()..];
            let end = rest.find(END)?;
            // One certificate per call, as `ghe-ssl-ca-certificate-install` takes one file at a time.
            if rest[end + END.len()..].contains(BEGIN) {
                return None;
            }
            &rest[..end]
        }
        None => text,
    };
    let s: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// `der` as PEM, 64 columns.
pub fn pem(der: &[u8]) -> String {
    use base64::Engine as _;
    let b = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for c in b.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(c).expect("base64"));
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

fn context(n: u8) -> Tag {
    Tag::ContextSpecific { constructed: true, number: TagNumber::new(n) }
}

/// The tag and contents of each element of `der`'s `tbsCertificate`.
fn tbs_fields(der: &[u8]) -> Option<Vec<(Tag, &[u8])>> {
    let (tag, cert, rest) = tlv(der)?;
    if tag != Tag::Sequence || !rest.is_empty() {
        return None;
    }
    let (tag, tbs, _) = tlv(cert)?;
    (tag == Tag::Sequence).then(|| elements(tbs))?
}

/// One TLV: its tag, its contents, and the bytes after it.
fn tlv(b: &[u8]) -> Option<(Tag, &[u8], &[u8])> {
    let mut r = SliceReader::new(b).ok()?;
    let h = Header::decode(&mut r).ok()?;
    let at = usize::try_from(u32::from(r.position())).ok()?;
    let len = usize::try_from(u32::from(h.length)).ok()?;
    let end = at.checked_add(len)?;
    (end <= b.len()).then(|| (h.tag, &b[at..end], &b[end..]))
}

/// Every TLV of `b`, or `None` when one does not parse.
fn elements(mut b: &[u8]) -> Option<Vec<(Tag, &[u8])>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let (t, c, rest) = tlv(b)?;
        out.push((t, c));
        b = rest;
    }
    Some(out)
}

/// `basicConstraints` (2.5.29.19) in `[3] Extensions`: `Some(true)` when present with `cA` true.
fn is_ca(ext: &[u8]) -> Option<bool> {
    const BASIC: &[u8] = &[0x55, 0x1d, 0x13];
    let (t, list, _) = tlv(ext)?;
    if t != Tag::Sequence {
        return None;
    }
    for (t, e) in elements(list)? {
        if t != Tag::Sequence {
            return None;
        }
        let parts = elements(e)?;
        if parts.first().map(|p| p.1) != Some(BASIC) {
            continue;
        }
        let value = parts.last()?;
        if value.0 != Tag::OctetString {
            return None;
        }
        // BasicConstraints ::= SEQUENCE { cA BOOLEAN DEFAULT FALSE, pathLenConstraint INTEGER OPTIONAL }
        let (t, bc, _) = tlv(value.1)?;
        if t != Tag::Sequence {
            return None;
        }
        return Some(elements(bc)?.first().is_some_and(|(t, v)| *t == Tag::Boolean && *v == [0xff]));
    }
    Some(false)
}

/// `Validity ::= SEQUENCE { notBefore Time, notAfter Time }`, `notAfter` as a time.
fn not_after(v: &[u8]) -> Option<Timestamp> {
    let parts = elements(v)?;
    let (t, s) = parts.get(1)?;
    let s = std::str::from_utf8(s).ok()?;
    // UTCTime YYMMDDHHMMSSZ (50 to 99 are 19xx), GeneralizedTime YYYYMMDDHHMMSSZ [doc: RFC 5280, 4.1.2.5].
    let full = match (*t, s.len()) {
        (Tag::UtcTime, 13) => format!("{}{s}", if &s[..2] >= "50" { "19" } else { "20" }),
        (Tag::GeneralizedTime, 15) => s.to_owned(),
        _ => return None,
    };
    if !full.ends_with('Z') || !full[..14].bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let iso = format!(
        "{}-{}-{}T{}:{}:{}Z",
        &full[0..4],
        &full[4..6],
        &full[6..8],
        &full[8..10],
        &full[10..12],
        &full[12..14]
    );
    crate::saml::utc_ms(&iso).map(Timestamp)
}

/// The subject's first commonName (2.5.4.3), for the list.
fn common_name(subject: &[u8]) -> Option<Box<str>> {
    const CN: &[u8] = &[0x55, 0x04, 0x03];
    for (_, set) in elements(subject)? {
        for (_, atv) in elements(set)? {
            let parts = elements(atv)?;
            if parts.first().map(|p| p.1) == Some(CN) {
                return std::str::from_utf8(parts.get(1)?.1).ok().map(|s| s.chars().take(200).collect());
            }
        }
    }
    None
}
