//! Splits one fuzz input into length-prefixed parts: each part is a big-endian `u16` length, then that many bytes,
//! and the last part takes what is left. `seeds/gen.py` writes the seeds in this shape.

pub fn parts<const N: usize>(mut data: &[u8]) -> [&[u8]; N] {
    let mut out = [&[][..]; N];
    for (i, slot) in out.iter_mut().enumerate() {
        if i + 1 == N {
            *slot = data;
            break;
        }
        let Some((len, rest)) = data.split_first_chunk::<2>() else { break };
        let n = usize::from(u16::from_be_bytes(*len)).min(rest.len());
        *slot = &rest[..n];
        data = &rest[n..];
    }
    out
}
