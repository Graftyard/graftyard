#!/usr/bin/env python3
"""M7-WP14, instance SAML's verifier (`crates/identity/src/saml.rs`; `design/SHARED.md`, "Instance SAML"): a
signature not checked, a digest not compared, the audience, recipient, or InResponseTo not checked, a comment or a
second assertion taken, and the NameID read by a search of the whole document instead of from the signed assertion,
which `xsw7_...`'s wrapped Subject catches. Each must fail `crates/identity/tests/saml.rs`. Uses plant121's `run`.
Run from the repository root:

    python3 tests/m0carried/plant460.py          # every mutant
    python3 tests/m0carried/plant460.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

SAML = 'crates/identity/src/saml.rs'
SAML_T = ['cargo', 'test', '-q', '-p', 'graftyard-identity', '--test', 'saml']
MUTANTS = [
    ("a signature is never verified", SAML,
     '        verify_signature(src, *sig, &key)?;\n',
     '        let _ = (src, sig, &key);\n', SAML_T),
    ("the audience is not checked", SAML,
     '    if restrictions.is_empty() || !restrictions.iter().all(names_us) {\n',
     '    if false && (restrictions.is_empty() || !restrictions.iter().all(names_us)) {\n', SAML_T),
    ("the recipient is not checked", SAML,
     '        if data.attribute("Recipient") != Some(sp.acs) {\n',
     '        if false && data.attribute("Recipient") != Some(sp.acs) {\n', SAML_T),
    ("the bearer's InResponseTo is not checked", SAML,
     '        if data.attribute("InResponseTo") != Some(request_id) {\n',
     '        if false && data.attribute("InResponseTo") != Some(request_id) {\n', SAML_T),
    ("a comment is accepted", SAML,
     '        if n.is_comment() {\n',
     '        if false && n.is_comment() {\n', SAML_T),
    ("two assertions are accepted, the first read", SAML,
     '    let [assertion] = assertions[..] else { return Err(SamlError::Assertions) };\n',
     '    let Some(&assertion) = assertions.first() else { return Err(SamlError::Assertions) };\n', SAML_T),
    ("the NameID is found by a search of the whole document", SAML,
     '        one_child(subject, ASSERTION, "NameID").map_err(|_| SamlError::Subject)?.ok_or(SamlError::Subject)?;\n',
     '        doc.descendants().find(|n| n.has_tag_name((ASSERTION, "NameID"))).ok_or(SamlError::Subject)?;\n', SAML_T),
    ("a reference's digest is not compared", SAML,
     '    if computed[..] != expected[..] {\n',
     '    if false && computed[..] != expected[..] {\n', SAML_T),
]

if __name__ == '__main__':
    run(MUTANTS)
