//! A directory's replies to one LDAP sign-in (`graftyard_identity::ldap::SignIn::feed`), as the edge's socket hands
//! them over: the first byte picks plain or StartTLS and one or two search bases, and the rest arrives in chunks whose
//! sizes the next bytes pick, so a message split across reads is covered. Nothing panics, and a sign-in that ends
//! with a user names the login typed, whatever the directory sent (`design/SHARED.md`, "Instance LDAP").
#![no_main]

use graftyard_identity::LdapEncryption;
use graftyard_identity::ldap::{LdapSettings, SignIn, Step, take_message};
use libfuzzer_sys::fuzz_target;

const LOGIN: &str = "alice";

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else { return };
    // `take_message` alone: a message it takes is removed from the front, and nothing else is.
    let mut buf = rest.to_vec();
    if let Ok(Some(_)) = take_message(&mut buf) {
        assert!(buf.len() < rest.len());
        assert!(rest.ends_with(&buf));
    }
    let s = LdapSettings {
        encryption: if mode & 1 == 0 { LdapEncryption::Plain } else { LdapEncryption::StartTls },
        bind_dn: "cn=search,dc=example,dc=com".into(),
        bind_password: "search-pass".into(),
        bases: if mode & 2 == 0 { vec!["dc=example,dc=com".into()] } else { vec!["ou=a,dc=x".into(), "ou=b,dc=x".into()] },
        uid_attr: "uid".into(),
    };
    let (mut si, _) = SignIn::start(s, LOGIN, "pw").expect("a login and a password");
    // Chunk sizes from the mode's high bits: 0 feeds everything at once.
    let chunk = usize::from(mode >> 2);
    let chunks: Vec<&[u8]> = if chunk == 0 { vec![rest] } else { rest.chunks(chunk).collect() };
    for c in chunks {
        let mut step = si.feed(c);
        // `feed` answers at the first request it owes; the replies after it are still buffered, as the edge's next
        // read would find them.
        while matches!(step, Step::Send(_) | Step::StartTls(_)) {
            step = si.feed(&[]);
        }
        match step {
            Step::Done(Ok(u)) => {
                assert!(u.uid.eq_ignore_ascii_case(LOGIN), "signed in as {u:?}");
                return;
            }
            Step::Done(Err(_)) => return,
            Step::Send(_) | Step::StartTls(_) | Step::Wait => {}
        }
    }
});
