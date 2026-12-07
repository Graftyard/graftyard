//! Instance LDAP's client (`design/SHARED.md`, "Instance LDAP"; M7-WP14, BF-86's LDAP clause): the smallest LDAPv3
//! client a GHES-style sign-in needs, as pure BER encode and decode with no I/O, so it builds for wasm32 and the edge
//! only carries its bytes over a socket (`workers/edge/src/ldap.rs`).
//!
//! A sign-in (`SignIn`) is RFC 4511's messages in this order [doc: https://www.rfc-editor.org/rfc/rfc4511]:
//!
//! 1. With `StartTls`, the StartTLS `ExtendedRequest` (RFC 4511 4.14), after whose success the edge upgrades the
//!    socket (`Step::StartTls`).
//! 2. A simple `BindRequest` as the configured search user (GHES's "Domain search user").
//! 3. One `SearchRequest` per base: scope `wholeSubtree`, `neverDerefAliases`, size limit 2, an `equalityMatch` on
//!    `uid_attr` with the login as typed, and only `uid_attr` returned. The filter is BER, not RFC 4515's string form,
//!    so the login is an octet string inside one `AttributeValueAssertion` and no character in it changes the
//!    filter: `*` and `)(` are matched as themselves.
//! 4. Exactly one entry over every base whose `uid_attr` value is the login typed (ASCII case aside) is required, or
//!    the sign-in is refused (`NoEntry`, `TwoEntries`). An entry with another uid is ignored, so a directory that
//!    reads the equality value as a pattern cannot widen the match.
//! 5. A simple `BindRequest` as that entry's DN with the password. An empty password is refused before any byte is
//!    sent, because a simple bind with a DN and no password is RFC 4513's unauthenticated bind, which a server may
//!    answer success [doc: https://www.rfc-editor.org/rfc/rfc4513, 5.1.2].
//!
//! Every response must answer the request in flight (its message ID), each message is at most `LDAP_MESSAGE_MAX`, and
//! anything else ends the sign-in as the directory's error (`LdapFail::is_user` false), which the edge logs and
//! answers 503; the user's own failures all answer the same 401.

use sha2::Digest as _;

use crate::org::LdapEncryption;

/// The largest LDAP message taken [guess: a search returns one short attribute per entry and at most two entries].
pub const LDAP_MESSAGE_MAX: usize = 64 * 1024;
/// The whole sign-in's bound on the edge, from connect to the user's bind: GHES's LDAP timeout [doc:
/// https://docs.github.com/en/enterprise-server@3.22/admin/managing-iam/using-ldap-for-enterprise-iam/using-ldap].
pub const LDAP_WITHIN_S: u64 = 10;
/// The longest login typed, in bytes [guess].
pub const LDAP_LOGIN_MAX: usize = 256;
/// The most search bases a config names [guess].
pub const LDAP_BASES_MAX: usize = 8;
/// RFC 4511 4.14.1's StartTLS OID.
const STARTTLS_OID: &[u8] = b"1.3.6.1.4.1.1466.20037";

/// What the edge needs for one sign-in: the config with the search user's password unwrapped.
#[derive(Clone, Debug)]
pub struct LdapSettings {
    pub encryption: LdapEncryption,
    pub bind_dn: String,
    pub bind_password: String,
    pub bases: Vec<String>,
    pub uid_attr: String,
}

/// The directory's user after its own bind succeeded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LdapUser {
    pub dn: String,
    /// The first value of `uid_attr`, which the login is made from (`Login::from_idp`).
    pub uid: String,
}

/// Why a sign-in ended without a user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LdapFail {
    // The user's: every one answers "Incorrect username or password."
    EmptyLogin,
    EmptyPassword,
    NoEntry,
    TwoEntries,
    /// The user's bind answered this result code (49 for a wrong password).
    UserBind(u32),
    // The directory's: logged, answered 503.
    /// Bytes that are not the BER this client reads, a message over `LDAP_MESSAGE_MAX`, or a response to another
    /// message ID.
    Protocol(&'static str),
    StartTls(u32),
    ServiceBind(u32),
    Search(u32),
    /// The one entry has no `uid_attr` value in UTF-8.
    NoUid,
    /// The directory closed the connection, or the socket failed.
    Closed,
}

impl LdapFail {
    /// The user's own failure, as opposed to the directory's.
    pub fn is_user(&self) -> bool {
        matches!(
            self,
            LdapFail::EmptyLogin
                | LdapFail::EmptyPassword
                | LdapFail::NoEntry
                | LdapFail::TwoEntries
                | LdapFail::UserBind(_)
        )
    }
}

/// What the edge does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Write these bytes, then read.
    Send(Vec<u8>),
    /// Upgrade the socket to TLS, then write these bytes and read.
    StartTls(Vec<u8>),
    /// Read more.
    Wait,
    Done(Result<LdapUser, LdapFail>),
}

/// The subject an LDAP sign-in binds the account to (`IdentityOp::LdapSignIn`): the SHA-256 of the entry's DN with
/// ASCII case folded, since a DN's attribute types and the usual values match without case.
pub fn subject_digest(dn: &str) -> [u8; 32] {
    let mut h = sha2::Sha256::new();
    h.update(b"graftyard/ldap/dn\0");
    h.update(dn.to_ascii_lowercase().as_bytes());
    h.finalize().into()
}

// ---- BER writing (RFC 4511 5.1: definite lengths, minimal encodings) ----

fn put_len(out: &mut Vec<u8>, n: usize) {
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let b = (n as u32).to_be_bytes();
        let skip = b.iter().take_while(|x| **x == 0).count();
        out.push(0x80 | (4 - skip) as u8);
        out.extend_from_slice(&b[skip..]);
    }
}

fn tlv(out: &mut Vec<u8>, tag: u8, body: &[u8]) {
    out.push(tag);
    put_len(out, body.len());
    out.extend_from_slice(body);
}

/// A non-negative INTEGER or ENUMERATED's minimal two's-complement body.
fn int_body(v: u32) -> Vec<u8> {
    let b = v.to_be_bytes();
    let mut i = b.iter().take_while(|x| **x == 0).count().min(3);
    if b[i] & 0x80 != 0 {
        if i == 0 {
            return [&[0][..], &b[..]].concat();
        }
        i -= 1;
    }
    b[i..].to_vec()
}

fn message(id: u32, op: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    tlv(&mut body, 0x02, &int_body(id));
    body.extend_from_slice(op);
    let mut out = Vec::new();
    tlv(&mut out, 0x30, &body);
    out
}

/// A simple `BindRequest` (`[APPLICATION 0]`), LDAPv3.
pub fn bind_request(id: u32, dn: &str, password: &str) -> Vec<u8> {
    let mut b = Vec::new();
    tlv(&mut b, 0x02, &[3]);
    tlv(&mut b, 0x04, dn.as_bytes());
    tlv(&mut b, 0x80, password.as_bytes());
    let mut op = Vec::new();
    tlv(&mut op, 0x60, &b);
    message(id, &op)
}

/// A `SearchRequest` (`[APPLICATION 3]`) under `base` for entries whose `attr` equals `value`, returning `attr`.
pub fn search_request(id: u32, base: &str, attr: &str, value: &str) -> Vec<u8> {
    let mut b = Vec::new();
    tlv(&mut b, 0x04, base.as_bytes());
    tlv(&mut b, 0x0a, &[2]); // wholeSubtree
    tlv(&mut b, 0x0a, &[0]); // neverDerefAliases
    tlv(&mut b, 0x02, &[2]); // sizeLimit: a second entry is enough to refuse
    tlv(&mut b, 0x02, &int_body(LDAP_WITHIN_S as u32)); // timeLimit, seconds
    tlv(&mut b, 0x01, &[0]); // typesOnly FALSE
    let mut ava = Vec::new();
    tlv(&mut ava, 0x04, attr.as_bytes());
    tlv(&mut ava, 0x04, value.as_bytes());
    tlv(&mut b, 0xa3, &ava); // equalityMatch
    let mut attrs = Vec::new();
    tlv(&mut attrs, 0x04, attr.as_bytes());
    tlv(&mut b, 0x30, &attrs);
    let mut op = Vec::new();
    tlv(&mut op, 0x63, &b);
    message(id, &op)
}

/// An `UnbindRequest` (`[APPLICATION 2] NULL`).
pub fn unbind_request(id: u32) -> Vec<u8> {
    message(id, &[0x42, 0x00])
}

/// The StartTLS `ExtendedRequest` (`[APPLICATION 23]`).
pub fn starttls_request(id: u32) -> Vec<u8> {
    let mut b = Vec::new();
    tlv(&mut b, 0x80, STARTTLS_OID);
    let mut op = Vec::new();
    tlv(&mut op, 0x77, &b);
    message(id, &op)
}

// ---- BER reading ----

#[derive(Clone, Copy)]
struct Tlv<'a> {
    tag: u8,
    body: &'a [u8],
}

/// The TLV at the start of `b` and its whole length, `Ok(None)` when `b` holds only part of it.
fn read_tlv(b: &[u8]) -> Result<Option<(Tlv<'_>, usize)>, LdapFail> {
    let bad = LdapFail::Protocol;
    if b.len() < 2 {
        return Ok(None);
    }
    let tag = b[0];
    if tag & 0x1f == 0x1f {
        return Err(bad("a multi-byte tag"));
    }
    let (len, head) = match b[1] {
        n if n < 0x80 => (n as usize, 2),
        0x80 => return Err(bad("an indefinite length")),
        n => {
            let k = (n & 0x7f) as usize;
            if k > 4 {
                return Err(bad("a length over 4 bytes"));
            }
            if b.len() < 2 + k {
                return Ok(None);
            }
            (b[2..2 + k].iter().fold(0usize, |a, x| (a << 8) | *x as usize), 2 + k)
        }
    };
    if len > LDAP_MESSAGE_MAX {
        return Err(bad("a message over LDAP_MESSAGE_MAX"));
    }
    if b.len() < head + len {
        return Ok(None);
    }
    Ok(Some((Tlv { tag, body: &b[head..head + len] }, head + len)))
}

/// Every TLV in a constructed body, which must hold whole TLVs only.
fn items(mut b: &[u8]) -> Result<Vec<Tlv<'_>>, LdapFail> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let Some((t, n)) = read_tlv(b)? else { return Err(LdapFail::Protocol("a truncated element")) };
        out.push(t);
        b = &b[n..];
    }
    Ok(out)
}

fn uint(t: Option<&Tlv<'_>>, tag: u8) -> Result<u32, LdapFail> {
    let t = t.filter(|t| t.tag == tag).ok_or(LdapFail::Protocol("an integer is missing"))?;
    if t.body.is_empty() || t.body.len() > 5 || t.body[0] & 0x80 != 0 {
        return Err(LdapFail::Protocol("an integer out of range"));
    }
    let v = t.body.iter().fold(0u64, |a, x| (a << 8) | *x as u64);
    u32::try_from(v).map_err(|_| LdapFail::Protocol("an integer out of range"))
}

fn octets<'a>(t: Option<&Tlv<'a>>) -> Result<&'a [u8], LdapFail> {
    t.filter(|t| t.tag == 0x04).map(|t| t.body).ok_or(LdapFail::Protocol("a string is missing"))
}

/// A response this client reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Response {
    Bind(u32),
    /// A `SearchResultEntry`: its DN and the values of each attribute returned.
    Entry {
        dn: Vec<u8>,
        attrs: Vec<(Vec<u8>, Vec<Vec<u8>>)>,
    },
    Reference,
    Done(u32),
    Extended(u32),
}

/// One whole message from the front of `buf`, removed from it; `Ok(None)` until one has arrived.
pub fn take_message(buf: &mut Vec<u8>) -> Result<Option<(u32, Response)>, LdapFail> {
    let Some((t, n)) = read_tlv(buf)? else { return Ok(None) };
    if t.tag != 0x30 {
        return Err(LdapFail::Protocol("a message is not a SEQUENCE"));
    }
    let m = parse_message(t.body)?;
    buf.drain(..n);
    Ok(Some(m))
}

fn parse_message(b: &[u8]) -> Result<(u32, Response), LdapFail> {
    let it = items(b)?;
    let id = uint(it.first(), 0x02)?;
    let op = it.get(1).ok_or(LdapFail::Protocol("no protocolOp"))?;
    // LDAPResult's resultCode, the first element of each result's body.
    let code = || uint(items(op.body)?.first(), 0x0a);
    let r = match op.tag {
        0x61 => Response::Bind(code()?),
        0x64 => {
            let e = items(op.body)?;
            let dn = octets(e.first())?.to_vec();
            let attrs = e.get(1).filter(|t| t.tag == 0x30).ok_or(LdapFail::Protocol("an entry has no attributes"))?;
            let mut out = Vec::new();
            for a in items(attrs.body)? {
                if a.tag != 0x30 {
                    return Err(LdapFail::Protocol("an attribute is not a SEQUENCE"));
                }
                let p = items(a.body)?;
                let vals =
                    p.get(1).filter(|t| t.tag == 0x31).ok_or(LdapFail::Protocol("an attribute has no values"))?;
                let vals =
                    items(vals.body)?.iter().map(|v| octets(Some(v)).map(<[u8]>::to_vec)).collect::<Result<_, _>>()?;
                out.push((octets(p.first())?.to_vec(), vals));
            }
            Response::Entry { dn, attrs: out }
        }
        0x73 => Response::Reference,
        0x65 => Response::Done(code()?),
        0x78 => Response::Extended(code()?),
        _ => return Err(LdapFail::Protocol("an unexpected protocolOp")),
    };
    Ok((id, r))
}

// ---- the sign-in ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    StartTls,
    ServiceBind,
    Search(usize),
    UserBind,
    Over,
}

/// One sign-in's conversation. `start` gives the first bytes; `feed` takes what the directory sent.
pub struct SignIn {
    s: LdapSettings,
    login: String,
    password: String,
    id: u32,
    phase: Phase,
    found: Vec<LdapUser>,
    buf: Vec<u8>,
}

impl SignIn {
    /// The conversation and its first step, or the user's refusal before any byte: an empty login or password, or a
    /// login over `LDAP_LOGIN_MAX`.
    pub fn start(s: LdapSettings, login: &str, password: &str) -> Result<(SignIn, Step), LdapFail> {
        if login.is_empty() || login.len() > LDAP_LOGIN_MAX {
            return Err(LdapFail::EmptyLogin);
        }
        if password.is_empty() {
            return Err(LdapFail::EmptyPassword);
        }
        let phase = if s.encryption == LdapEncryption::StartTls { Phase::StartTls } else { Phase::ServiceBind };
        let me = SignIn {
            s,
            login: login.to_owned(),
            password: password.to_owned(),
            id: 1,
            phase,
            found: Vec::new(),
            buf: Vec::new(),
        };
        let first = match phase {
            Phase::StartTls => starttls_request(1),
            _ => me.service_bind(),
        };
        Ok((me, Step::Send(first)))
    }

    fn service_bind(&self) -> Vec<u8> {
        bind_request(self.id, &self.s.bind_dn, &self.s.bind_password)
    }

    fn next_id(&mut self) -> u32 {
        self.id += 1;
        self.id
    }

    fn search(&mut self, base: usize) -> Step {
        self.phase = Phase::Search(base);
        let id = self.next_id();
        Step::Send(search_request(id, &self.s.bases[base], &self.s.uid_attr, &self.login))
    }

    fn end(&mut self, r: Result<LdapUser, LdapFail>) -> Step {
        self.phase = Phase::Over;
        Step::Done(r)
    }

    /// The `UnbindRequest` that ends the connection politely, sent after `Done`.
    pub fn unbind(&mut self) -> Vec<u8> {
        let id = self.next_id();
        unbind_request(id)
    }

    /// Takes the directory's bytes and says what to do next.
    pub fn feed(&mut self, bytes: &[u8]) -> Step {
        if self.phase == Phase::Over {
            return Step::Done(Err(LdapFail::Protocol("bytes after the end")));
        }
        self.buf.extend_from_slice(bytes);
        loop {
            let (id, r) = match take_message(&mut self.buf) {
                Ok(Some(m)) => m,
                Ok(None) => return Step::Wait,
                Err(e) => return self.end(Err(e)),
            };
            if id != self.id {
                return self.end(Err(LdapFail::Protocol("a response to another message ID")));
            }
            match self.on(r) {
                Step::Wait => continue,
                s => return s,
            }
        }
    }

    fn on(&mut self, r: Response) -> Step {
        match (self.phase, r) {
            (Phase::StartTls, Response::Extended(0)) => {
                self.phase = Phase::ServiceBind;
                self.next_id();
                Step::StartTls(self.service_bind())
            }
            (Phase::StartTls, Response::Extended(c)) => self.end(Err(LdapFail::StartTls(c))),
            (Phase::ServiceBind, Response::Bind(0)) => self.search(0),
            (Phase::ServiceBind, Response::Bind(c)) => self.end(Err(LdapFail::ServiceBind(c))),
            (Phase::Search(_), Response::Entry { dn, attrs }) => {
                let uid = attrs
                    .iter()
                    .find(|(t, _)| t.eq_ignore_ascii_case(self.s.uid_attr.as_bytes()))
                    .and_then(|(_, v)| v.first())
                    .and_then(|v| std::str::from_utf8(v).ok());
                let (Ok(dn), Some(uid)) = (String::from_utf8(dn), uid) else { return self.end(Err(LdapFail::NoUid)) };
                // Only an entry whose uid is the login typed counts: a directory that reads the value as a pattern
                // (GLAuth 2.5.5 matches `*` in an equality value) cannot widen the match.
                if !uid.eq_ignore_ascii_case(&self.login) {
                    return Step::Wait;
                }
                // Overlapping bases return one entry twice: it is still one user.
                if !self.found.iter().any(|u| u.dn.eq_ignore_ascii_case(&dn)) {
                    self.found.push(LdapUser { dn, uid: uid.to_owned() });
                }
                if self.found.len() > 1 {
                    return self.end(Err(LdapFail::TwoEntries));
                }
                Step::Wait
            }
            (Phase::Search(_), Response::Reference) => Step::Wait,
            // sizeLimitExceeded: a second entry matched.
            (Phase::Search(_), Response::Done(4)) => self.end(Err(LdapFail::TwoEntries)),
            (Phase::Search(i), Response::Done(0)) if i + 1 < self.s.bases.len() => self.search(i + 1),
            (Phase::Search(_), Response::Done(0)) => match self.found.first().cloned() {
                None => self.end(Err(LdapFail::NoEntry)),
                Some(u) => {
                    self.phase = Phase::UserBind;
                    let id = self.next_id();
                    Step::Send(bind_request(id, &u.dn, &self.password))
                }
            },
            (Phase::Search(_), Response::Done(c)) => self.end(Err(LdapFail::Search(c))),
            (Phase::UserBind, Response::Bind(0)) => {
                let u = self.found[0].clone();
                self.end(Ok(u))
            }
            (Phase::UserBind, Response::Bind(c)) => self.end(Err(LdapFail::UserBind(c))),
            _ => self.end(Err(LdapFail::Protocol("a response this step does not take"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_and_lengths_are_minimal() {
        assert_eq!(int_body(0), [0]);
        assert_eq!(int_body(127), [127]);
        assert_eq!(int_body(128), [0, 128]);
        assert_eq!(int_body(256), [1, 0]);
        assert_eq!(int_body(u32::MAX), [0, 255, 255, 255, 255]);
        let mut v = Vec::new();
        put_len(&mut v, 300);
        assert_eq!(v, [0x82, 1, 44]);
    }
}
