//! Armored OpenPGP public keys as `POST /user/gpg_keys` takes them (`graftyard_identity::gpg::parse`). The first byte
//! picks the input's form: the bytes as the armored text, or the bytes as the binary packets, which this target
//! armors (with a correct CRC-24 when the byte says so) so the fuzzer reaches the packet parser without fighting
//! base64. Nothing panics; a parsed key's addresses are lowercase, distinct and hold an `@`, and its key packets carry
//! their new-format tags.
#![no_main]

use base64::Engine as _;
use graftyard_identity::gpg::parse;
use libfuzzer_sys::fuzz_target;

fn crc24(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xB704CE;
    for b in data {
        crc ^= u32::from(*b) << 16;
        for _ in 0..8 {
            crc <<= 1;
            if crc & 0x1000000 != 0 {
                crc ^= 0x1864CFB;
            }
        }
    }
    crc & 0xFFFFFF
}

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else { return };
    let text = if mode & 1 == 0 {
        let Ok(t) = std::str::from_utf8(rest) else { return };
        t.to_owned()
    } else {
        let b64 = base64::engine::general_purpose::STANDARD;
        let body: String = b64.encode(rest).as_bytes().chunks(64).map(|l| format!("{}\n", std::str::from_utf8(l).unwrap())).collect();
        let crc = if mode & 2 == 0 { String::new() } else { format!("={}\n", b64.encode(&crc24(rest).to_be_bytes()[1..])) };
        format!("-----BEGIN PGP PUBLIC KEY BLOCK-----\n\n{body}{crc}-----END PGP PUBLIC KEY BLOCK-----\n")
    };
    if let Some(k) = parse(&text) {
        assert_eq!(k.primary.packet.first(), Some(&0xC6));
        assert!(k.subkeys.iter().all(|s| s.packet.first() == Some(&0xCE)));
        for (i, e) in k.emails.iter().enumerate() {
            assert!(e.contains('@') && **e == e.to_ascii_lowercase(), "{e}");
            assert!(!k.emails[..i].contains(e));
        }
    }
});
