//! M7-WP14's container registry rows on the owner's `Authz` chain (`design/SHARED.md`, "Container registry"; BF-86's
//! registry clause). A package is its namespace owner's, as GHES's default for a package not linked to a repository,
//! so its manifests and tags are rows of the owner's fold, beside its repositories' names:
//!
//! - `AuthzOp::PutPackageManifest` commits one manifest by digest with its media type, size and the blobs it names,
//!   and with `tag` points that tag at it. `decide` refuses a manifest over `MANIFEST_MAX` or naming over `BLOBS_MAX`
//!   blobs (`BadRecord`), and a tag move whose `expect` is not the digest the tag names now (`TagMoved`), which is
//!   SHARED's tags as conditional records.
//! - `AuthzOp::DeletePackageManifest` drops a manifest and every tag that names it.
//!
//! The blobs themselves are R2 objects the edge checks before it commits (`workers/edge/src/registry.rs`). Format
//! 0x12.27; the rows are `ScimRows`' trailing part, so a fold that never held one keeps 0x12.26's bytes.

use std::collections::BTreeMap;

use graftyard_types::{Digest, Timestamp};
use serde::{Deserialize, Serialize};

/// The largest manifest a push may commit, in bytes: GHCR's limit [doc: GitHub's "Working with the Container
/// registry" names 4 MB for a manifest; inference: GHES 3.22 keeps it].
pub const MANIFEST_MAX: u64 = 4 << 20;
/// The most blobs one manifest may name [guess: an image with a config and 1,023 layers; Docker's own limit is 127
/// layers].
pub const BLOBS_MAX: usize = 1024;
/// The longest package name, slashes included, in bytes [guess: the OCI spec recommends hosts allow 255 characters
/// for the whole `<name>`].
pub const NAME_MAX: usize = 255;
/// The longest tag: the OCI spec's `[a-zA-Z0-9_][a-zA-Z0-9._-]{0,127}`.
pub const TAG_MAX: usize = 128;
/// The longest media type kept [guess: the spec's types are under 80 bytes].
pub const MEDIA_TYPE_MAX: usize = 255;

/// A package name below its owner: the OCI spec's path components `[a-z0-9]+((\.|_|__|-+)[a-z0-9]+)*`, joined by
/// `/`, at most `NAME_MAX` bytes. The owner's login is not part of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PackageName(Box<str>);

impl PackageName {
    pub fn parse(s: &str) -> Option<PackageName> {
        let ok = !s.is_empty() && s.len() <= NAME_MAX && s.split('/').all(component);
        ok.then(|| PackageName(s.into()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One path component: lowercase letters and digits, with single `.` or `_`, a double `__`, or runs of `-` between
/// them.
fn component(c: &str) -> bool {
    let b = c.as_bytes();
    let alnum = |x: u8| x.is_ascii_lowercase() || x.is_ascii_digit();
    if b.is_empty() || !alnum(b[0]) || !alnum(b[b.len() - 1]) {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        if alnum(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && !alnum(b[i]) {
            i += 1;
        }
        let sep = &c[start..i];
        if !(sep == "." || sep == "_" || sep == "__" || sep.bytes().all(|x| x == b'-')) {
            return false;
        }
    }
    true
}

/// A tag: the OCI spec's `[a-zA-Z0-9_][a-zA-Z0-9._-]{0,127}`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Tag(Box<str>);

impl Tag {
    pub fn parse(s: &str) -> Option<Tag> {
        let b = s.as_bytes();
        let first = |x: u8| x.is_ascii_alphanumeric() || x == b'_';
        let rest = |x: u8| first(x) || x == b'.' || x == b'-';
        let ok = !b.is_empty() && b.len() <= TAG_MAX && first(b[0]) && b[1..].iter().all(|x| rest(*x));
        ok.then(|| Tag(s.into()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A `sha256:<64 lowercase hex>` digest, the only algorithm this registry takes (the OCI spec's `sha256` is the one
/// every client sends).
pub fn parse_digest(s: &str) -> Option<Digest> {
    let hex = s.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .then(|| Digest::parse_hex(hex))
        .flatten()
}

/// `sha256:<hex>`, the form every route and reply names a digest in.
pub fn digest_str(d: &Digest) -> String {
    format!("sha256:{}", d.hex())
}

/// One committed manifest: what `GET .../manifests/<digest>` answers with, beside its bytes in the buckets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestRow {
    pub media_type: Box<str>,
    pub bytes: u64,
    /// Every blob it names (its config and layers, or an index's manifests), in its own order.
    pub blobs: Vec<Digest>,
    pub at: Timestamp,
}

impl ManifestRow {
    pub fn fits(&self) -> bool {
        self.bytes <= MANIFEST_MAX
            && self.blobs.len() <= BLOBS_MAX
            && !self.media_type.is_empty()
            && self.media_type.len() <= MEDIA_TYPE_MAX
    }
}

/// One package's rows: its manifests by digest and its tags.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub manifests: BTreeMap<Digest, ManifestRow>,
    pub tags: BTreeMap<Tag, Digest>,
}

/// The owner's packages by name; then F227's S/MIME roots (format 0x12.28, `crate::smime`) as a trailing part, so a
/// fold that never held one keeps 0x12.27's bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageRows {
    pub packages: BTreeMap<PackageName, Package>,
    pub more: crate::smime::SmimeRows,
}

crate::compat::tail_serde!(PackageRows {
    packages: BTreeMap<PackageName, Package>,
} more: crate::smime::SmimeRows);

impl PackageRows {
    pub fn package(&self, name: &PackageName) -> Option<&Package> {
        self.packages.get(name)
    }

    /// The digest `reference` names in `name`: a tag's, or the digest itself when that manifest is committed.
    pub fn resolve(&self, name: &PackageName, reference: &str) -> Option<(Digest, &ManifestRow)> {
        let p = self.packages.get(name)?;
        let d = match parse_digest(reference) {
            Some(d) => d,
            None => *p.tags.get(&Tag::parse(reference)?)?,
        };
        p.manifests.get(&d).map(|m| (d, m))
    }

    pub fn write(&mut self, ev: &PackageEvent) {
        match ev {
            PackageEvent::Manifest { name, digest, row: Some(r) } => {
                self.packages.entry(name.clone()).or_default().manifests.insert(*digest, r.clone());
            }
            PackageEvent::Manifest { name, digest, row: None } => {
                if let Some(p) = self.packages.get_mut(name) {
                    p.manifests.remove(digest);
                    p.tags.retain(|_, d| d != digest);
                    if p.manifests.is_empty() {
                        self.packages.remove(name);
                    }
                }
            }
            PackageEvent::Tag { name, tag, digest: Some(d) } => {
                self.packages.entry(name.clone()).or_default().tags.insert(tag.clone(), *d);
            }
            PackageEvent::Tag { name, tag, digest: None } => {
                if let Some(p) = self.packages.get_mut(name) {
                    p.tags.remove(tag);
                }
            }
        }
    }

    /// A follower's check of one event against the rows before it: a tag points only at a committed manifest of its
    /// package, and a manifest row fits. `None` when the event is consistent.
    pub fn refusal(&self, ev: &PackageEvent) -> Option<String> {
        match ev {
            PackageEvent::Manifest { name, digest, row: Some(r) } if !r.fits() => {
                Some(format!("{}@{} does not fit", name.as_str(), digest_str(digest)))
            }
            PackageEvent::Tag { name, tag, digest: Some(d) }
                if !self.packages.get(name).is_some_and(|p| p.manifests.contains_key(d)) =>
            {
                Some(format!("{}:{} names {} with no manifest row", name.as_str(), tag.as_str(), digest_str(d)))
            }
            _ => None,
        }
    }
}

/// The events `PutPackageManifest` and `DeletePackageManifest` write, inside `AuthzEvent::Package`.
///
/// Wire tags: postcard by position, JSON by name (`crates/git/tests/wire_tags.golden`). Add a variant only at the end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackageEvent {
    /// A manifest row, or `None` when it is deleted (which drops every tag naming it).
    Manifest { name: PackageName, digest: Digest, row: Option<ManifestRow> },
    /// A tag set to a manifest, or `None` to drop it.
    Tag { name: PackageName, tag: Tag, digest: Option<Digest> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_tags_follow_the_spec() {
        for ok in ["a", "img", "a/b", "my-app/web_1", "a__b", "a---b", "x.y/z9"] {
            assert!(PackageName::parse(ok).is_some(), "{ok}");
        }
        for bad in ["", "A", "a/", "/a", "a//b", "-a", "a-", "a._b", "a___b", "a..b", "a b", "ä"] {
            assert!(PackageName::parse(bad).is_none(), "{bad}");
        }
        assert!(PackageName::parse(&"a".repeat(NAME_MAX)).is_some());
        assert!(PackageName::parse(&"a".repeat(NAME_MAX + 1)).is_none());
        for ok in ["latest", "v1.2.3", "_x", "A-b.C"] {
            assert!(Tag::parse(ok).is_some(), "{ok}");
        }
        for bad in ["", ".a", "-a", "a/b", "a:b"] {
            assert!(Tag::parse(bad).is_none(), "{bad}");
        }
        assert!(Tag::parse(&"a".repeat(TAG_MAX)).is_some());
        assert!(Tag::parse(&"a".repeat(TAG_MAX + 1)).is_none());
    }

    #[test]
    fn a_digest_is_sha256_of_lowercase_hex() {
        let hex = "0123456789abcdef".repeat(4);
        assert_eq!(parse_digest(&format!("sha256:{hex}")).map(|d| digest_str(&d)), Some(format!("sha256:{hex}")));
        assert!(parse_digest(&format!("sha256:{}", hex.to_uppercase())).is_none());
        assert!(parse_digest(&format!("sha512:{hex}")).is_none());
        assert!(parse_digest(&format!("sha256:{}", &hex[1..])).is_none());
    }
}
