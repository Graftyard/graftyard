#!/usr/bin/env python3
"""Writes the seed corpora for the fuzz targets in `../fuzz_targets`, one directory per target, and
`oidc-jwks.json`. Signed seeds use the keys the targets trust, so the fuzzer starts past each signature check:

- `webauthn`: the P-256 key whose scalar is 32 bytes of 7.
- `ghs_token`: the Ed25519 key whose seed is 32 bytes of 5, kid 3.
- `oidc_id_token`: an RSA key this script draws once and keeps only as the public JWKS, since no new seed needs it.

Run from this directory: `python3 gen.py`. Needs `cryptography`."""

import base64, hashlib, json, os, struct
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, ed25519, padding, rsa

HERE = os.path.dirname(os.path.abspath(__file__))
FIX = os.path.join(HERE, "..", "..", "tests", "fixtures")


def b64u(b):
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


def put(target, name, data):
    d = os.path.join(HERE, target)
    os.makedirs(d, exist_ok=True)
    open(os.path.join(d, name), "wb").write(data)


def parts(*ps):
    """`common::parts`: each part but the last as a big-endian u16 length and its bytes."""
    out = b""
    for p in ps[:-1]:
        out += struct.pack(">H", len(p)) + p
    return out + ps[-1]


# ---- LDAP: RFC 4511 replies, as crates/identity/tests/ldap.rs builds them ----


def tlv(tag, body):
    assert len(body) < 128
    return bytes([tag, len(body)]) + body


def msg(i, op):
    return tlv(0x30, tlv(0x02, bytes([i])) + op)


def result(app, i, code):
    return msg(i, tlv(app, tlv(0x0A, bytes([code])) + tlv(0x04, b"") + tlv(0x04, b"")))


def entry(i, dn, uid):
    attr = tlv(0x30, tlv(0x04, b"uid") + tlv(0x31, tlv(0x04, uid)))
    return msg(i, tlv(0x64, tlv(0x04, dn) + tlv(0x30, attr)))


ok = result(0x61, 1, 0) + entry(2, b"cn=alice,dc=example,dc=com", b"alice") + result(0x65, 2, 0) + result(0x61, 3, 0)
put("ldap_reply", "plain-ok", bytes([0]) + ok)
put("ldap_reply", "plain-ok-chunked", bytes([4 * 7]) + ok)
tls = result(0x78, 1, 0) + result(0x61, 2, 0) + entry(3, b"cn=alice,dc=x", b"ALICE") + result(0x65, 3, 0) + result(0x61, 4, 0)
put("ldap_reply", "starttls-ok", bytes([1]) + tls)
two = result(0x61, 1, 0) + result(0x65, 2, 0) + entry(3, b"cn=alice,ou=b,dc=x", b"alice") + result(0x65, 3, 0) + result(0x61, 4, 0)
put("ldap_reply", "second-base", bytes([2]) + two)
put("ldap_reply", "two-entries", bytes([0]) + result(0x61, 1, 0) + entry(2, b"cn=a1", b"alice") + entry(2, b"cn=a2", b"alice") + result(0x65, 2, 0))
put("ldap_reply", "wrong-password", bytes([0]) + ok[: -len(result(0x61, 3, 0))] + result(0x61, 3, 49))
put("ldap_reply", "reference", bytes([0]) + result(0x61, 1, 0) + msg(2, tlv(0x73, tlv(0x04, b"ldap://x"))) + entry(2, b"cn=alice", b"alice") + result(0x65, 2, 0) + result(0x61, 3, 0))

# ---- WebAuthn, as crates/identity/src/webauthn.rs's tests build them ----

RP, ORIGIN, CHALLENGE = "graftyard.example", "https://graftyard.example", b"fuzz-challenge"
wk = ec.derive_private_key(int.from_bytes(bytes([7] * 32), "big"), ec.SECP256R1())
pub = wk.public_key().public_numbers()
x, y = pub.x.to_bytes(32, "big"), pub.y.to_bytes(32, "big")


def cd(kind):
    return json.dumps({"type": kind, "challenge": b64u(CHALLENGE), "origin": ORIGIN}).encode()


def auth(flags, counter, attested=b""):
    return hashlib.sha256(RP.encode()).digest() + bytes([flags]) + struct.pack(">I", counter) + attested


cred = b"credential-id-01"
cose = bytes([0xA5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]) + x + bytes([0x22, 0x58, 0x20]) + y
a = auth(0x41, 0, bytes(16) + struct.pack(">H", len(cred)) + cred + cose)
att = bytes([0xA3, 0x63]) + b"fmt" + bytes([0x64]) + b"none" + bytes([0x67]) + b"attStmt" + bytes([0xA0, 0x68]) + b"authData"
att += bytes([0x59, len(a) >> 8, len(a) & 0xFF]) + a
put("webauthn", "register", bytes([0]) + parts(att, cd("webauthn.create")))
for n, (flags, ctr) in enumerate([(0x01, 1), (0x05, 77)]):
    ad = auth(flags, ctr)
    c = cd("webauthn.get")
    sig = wk.sign(ad + hashlib.sha256(c).digest(), ec.ECDSA(hashes.SHA256()))
    put("webauthn", f"assert-{n}", bytes([1]) + parts(ad, c, sig))

# ---- ghs_ tokens, as crates/identity/src/stateless.rs signs them ----

gk = ed25519.Ed25519PrivateKey.from_private_bytes(bytes([5] * 32))
NOW_S = 1_800_000_000


def ghs(app, payload, kid="3", alg="EdDSA"):
    h = b64u(json.dumps({"alg": alg, "typ": "JWT", "kid": kid}, separators=(",", ":")).encode())
    p = b64u(json.dumps(payload, separators=(",", ":")).encode())
    s = b64u(gk.sign(f"{h}.{p}".encode()))
    return f"ghs_{app}_{h}.{p}.{s}".encode()


base = {"iss": 1234567, "ins": 42, "perms": {"contents": "write", "metadata": "read"}, "jti": "01JZ0000000000000000000000", "iat": NOW_S, "exp": NOW_S + 3600}
put("ghs_token", "all-repos", ghs(1234567, base))
put("ghs_token", "selected", ghs(1234567, dict(base, repos=[1000, 1001, 1002])))
put("ghs_token", "expired", ghs(1234567, dict(base, iat=NOW_S - 7200, exp=NOW_S - 3600)))
put("ghs_token", "too-long", ghs(1234567, dict(base, exp=NOW_S + 86400 * 2)))
put("ghs_token", "app-mismatch", ghs(7654321, base))
put("ghs_token", "other-kid", ghs(1234567, base, kid="9"))

# ---- GPG keys: the test fixtures, armored and as raw packets ----

for name in ("gpg-mona.asc", "gpg-devon.asc"):
    text = open(os.path.join(FIX, name), "rb").read()
    put("gpg_key", name, bytes([0]) + text)
    lines = text.decode().splitlines()
    body = "".join(l for l in lines[lines.index("") + 1 :] if l and not l.startswith("=") and not l.startswith("-----"))
    raw = base64.b64decode(body)
    put("gpg_key", name + ".raw", bytes([1]) + raw)
    put("gpg_key", name + ".raw-crc", bytes([3]) + raw)

# ---- OIDC ID tokens ----

jwks_path = os.path.join(HERE, "oidc-jwks.json")
rk = rsa.generate_private_key(public_exponent=65537, key_size=2048)
n = rk.public_key().public_numbers()
jwks = {"keys": [{"kty": "RSA", "kid": "k1", "alg": "RS256", "use": "sig", "n": b64u(n.n.to_bytes((n.n.bit_length() + 7) // 8, "big")), "e": b64u(n.e.to_bytes(3, "big"))}]}
open(jwks_path, "w").write(json.dumps(jwks))
NONCE = hashlib.sha256(b"fuzz-state").hexdigest()


def idt(claims, kid="k1"):
    h = b64u(json.dumps({"alg": "RS256", "kid": kid, "typ": "JWT"}).encode())
    p = b64u(json.dumps(claims).encode())
    s = b64u(rk.sign(f"{h}.{p}".encode(), padding.PKCS1v15(), hashes.SHA256()))
    return f"{h}.{p}.{s}".encode()


good = {"iss": "https://idp.example", "aud": "graftyard", "exp": NOW_S + 600, "iat": NOW_S, "nonce": NONCE, "sub": "u-1", "preferred_username": "Mona.Lisa@corp.example"}
put("oidc_id_token", "good", bytes([0]) + idt(good))
put("oidc_id_token", "aud-list", bytes([0]) + idt(dict(good, aud=["x", "graftyard"])))
put("oidc_id_token", "domain-login", bytes([0]) + idt(dict(good, preferred_username="CORP\\m7ya")))
put("oidc_id_token", "no-kid", bytes([0]) + idt(good, kid=None))
put("oidc_id_token", "expired", bytes([0]) + idt(dict(good, exp=NOW_S - 1)))
put("oidc_id_token", "own-jwks", bytes([1]) + parts(json.dumps(jwks).encode(), idt(good)))
print("seeds written")
