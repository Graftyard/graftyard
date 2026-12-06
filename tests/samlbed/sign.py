#!/usr/bin/env python3
"""samlbed's IdP (`drive.mjs`): one signed SAML response for the bed's edge, printed as base64. It reuses
`tests/samlcorpus/gen.py`'s `response()` and `sign()` with the TEST-ONLY key and certificate under
`crates/identity/tests/saml/` (never trust them), with the live SP (`https://<host>`, ACS `https://<host>/saml/consume`),
a fresh assertion and response ID (the edge's replay row is keyed by the assertion ID), and times relative to now:
NotBefore a minute ago, the bearer and Conditions NotOnOrAfter `until_s` ahead, SessionNotOnOrAfter `session_s` ahead.
The assertion is signed, as Okta signs it.

    /tmp/samlvenv/bin/python tests/samlbed/sign.py '{"name_id": "u@idp.example", "attrs": [["username", "u"]],
        "irt": "_<hex>", "host": "cw.example", "issuer": "https://idp.example", "session_s": 7200}'
"""
import base64
import datetime
import json
import os
import secrets
import sys

from cryptography.hazmat.primitives import serialization
from lxml import etree

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
sys.path.insert(0, os.path.join(ROOT, 'tests', 'samlcorpus'))
import gen  # noqa: E402

# gen.py's fixed times, replaced by now-relative ones.
FIXED_ISSUE = '2026-12-05T10:00:00.123Z'
FIXED_NOT_BEFORE = '2026-12-05T09:55:00.123Z'
FIXED_AUTHN = '2026-12-05T09:59:58.016Z'
FIXED_SESSION = 'SessionNotOnOrAfter="2026-12-05T18:00:00Z"'


def at(now, seconds):
    t = now + datetime.timedelta(seconds=seconds)
    return t.strftime('%Y-%m-%dT%H:%M:%S.') + f'{t.microsecond // 1000:03d}Z'


def main():
    o = json.loads(sys.argv[1])
    now = datetime.datetime.now(datetime.timezone.utc)
    sp, acs = f'https://{o["host"]}', f'https://{o["host"]}/saml/consume'
    until = at(now, o.get('until_s', 300))
    xml = gen.response(name_id=o['name_id'], fmt=o.get('format', gen.EMAIL),
                       attrs=[(n, None, v) for n, v in o.get('attrs', [])], audience=sp, recipient=acs,
                       issuer=o['issuer'], destination=acs, irt=o['irt'], bearer_until=until, until=until)
    session = o.get('session_s', 7200)
    for old, new in ((FIXED_ISSUE, at(now, 0)), (FIXED_NOT_BEFORE, at(now, -60)), (FIXED_AUTHN, at(now, -2)),
                     (FIXED_SESSION, f'SessionNotOnOrAfter="{at(now, session)}"' if session is not None else '')):
        assert xml.count(old) >= 1, old
        xml = xml.replace(old, new)
    assertion_id, response_id = f'_a{secrets.token_hex(16)}', f'_r{secrets.token_hex(16)}'
    xml = xml.replace(gen.ASSERTION_ID, assertion_id).replace(gen.RESPONSE_ID, response_id)
    key = serialization.load_pem_private_key(open(gen.path('idp-key.pem'), 'rb').read(), password=None)
    pem = open(gen.path('idp-cert.pem'), 'rb').read()
    root = gen.sign(gen.parse(xml), key, pem, f'#{assertion_id}')
    print(base64.b64encode(etree.tostring(root, xml_declaration=True, encoding='UTF-8')).decode())


if __name__ == '__main__':
    main()
