#!/usr/bin/env python3
"""Writes the SAML corpus `crates/identity/tests/saml.rs` and `crate::saml`'s unit tests read
(`design/SHARED.md`, "Instance SAML"; M7-WP14). Every signed fixture is signed by `signxml` and the exclusive c14n
outputs under `c14n/` come from lxml (libxml2), so the Rust verifier is checked against implementations it shares no
code with. The output is deterministic: RSA PKCS#1 v1.5 signing draws no randomness, and every time is fixed
(IssueInstant 2026-12-05T10:00:00Z; the tests verify at 10:01:00Z), so a rerun rewrites the same bytes.

The keys under `crates/identity/tests/saml/` are TEST-ONLY keys made for this corpus (`idp-key.pem` signs every
fixture, `other-key.pem` is the wrong IdP). They are created on the first run if absent and reused after, so a rerun
keeps them. Never trust them for anything.

Regenerate from the repository root:

    uv venv /tmp/samlvenv && VIRTUAL_ENV=/tmp/samlvenv uv pip install signxml==5.4.0 lxml cryptography
    /tmp/samlvenv/bin/python tests/samlcorpus/gen.py
"""
import base64
import copy
import datetime
import hashlib
import os

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import padding, rsa
from cryptography.x509.oid import NameOID
from lxml import etree
from signxml import SignatureConfiguration, XMLSigner, XMLVerifier

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
OUT = os.path.join(ROOT, 'crates', 'identity', 'tests', 'saml')

P = 'urn:oasis:names:tc:SAML:2.0:protocol'
A = 'urn:oasis:names:tc:SAML:2.0:assertion'
DS = 'http://www.w3.org/2000/09/xmldsig#'
EXC = 'http://www.w3.org/2001/10/xml-exc-c14n#'
NS = {'saml2p': P, 'saml2': A, 'ds': DS, 'ec': EXC}

SP = 'https://graftyard.example'
ACS = 'https://graftyard.example/saml/consume'
IDP = 'http://www.okta.com/exk1graftyardtest'
# `_` and the hex SHA-256 of the RelayState, as the edge draws an AuthnRequest's ID.
REQ = '_' + hashlib.sha256(b'relay-state-for-tests').hexdigest()
EMAIL = 'urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress'
UNSPEC = 'urn:oasis:names:tc:SAML:1.1:nameid-format:unspecified'
CLAIM_NAME = 'http://schemas.xmlsoap.org/ws/2005/05/identity/claims/name'
CLAIM_EMAIL = 'http://schemas.xmlsoap.org/ws/2005/05/identity/claims/emailaddress'
OKTA_ATTRS = [('firstName', None, 'Mona'), ('lastName', None, 'Octo'), ('email', None, 'm7ya@m7y.example'),
              ('username', None, 'mona.octo')]


def path(name):
    return os.path.join(OUT, name)


def key_and_cert(stem, cn):
    """The test-only key `<stem>-key.pem` (made once) and its self-signed certificate `<stem>-cert.pem`."""
    kp = path(f'{stem}-key.pem')
    if not os.path.exists(kp):
        k = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        open(kp, 'wb').write(k.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                             serialization.NoEncryption()))
    key = serialization.load_pem_private_key(open(kp, 'rb').read(), password=None)
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, cn)])
    utc = datetime.timezone.utc
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
            .serial_number(1).not_valid_before(datetime.datetime(2026, 1, 1, tzinfo=utc))
            .not_valid_after(datetime.datetime(2036, 1, 1, tzinfo=utc)).sign(key, hashes.SHA256()))
    pem = cert.public_bytes(serialization.Encoding.PEM)
    open(path(f'{stem}-cert.pem'), 'wb').write(pem)
    return key, pem


def attribute(name, friendly, value):
    f = f' FriendlyName="{friendly}"' if friendly else ''
    return (f'<saml2:Attribute Name="{name}"{f} NameFormat="urn:oasis:names:tc:SAML:2.0:attrname-format:unspecified">'
            '<saml2:AttributeValue xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:type="xs:string">'
            f'{value}</saml2:AttributeValue></saml2:Attribute>')


def response(*, name_id='m7ya@m7y.example', fmt=EMAIL, attrs=OKTA_ATTRS, audience=SP, recipient=ACS, issuer=IDP,
             destination=ACS, irt=REQ, bearer_until='2026-12-05T10:05:00.123Z',
             until='2026-12-05T10:05:00.123Z', sig_in='assertion'):
    """An Okta-shaped response (`saml2p:`/`saml2:` prefixes, the signature after the assertion's Issuer) with a
    signxml placeholder where the signature goes: in the assertion, the response, or (`both`) the assertion first."""
    place = '<ds:Signature xmlns:ds="http://www.w3.org/2000/09/xmldsig#" Id="placeholder"></ds:Signature>'
    irt_attr = f' InResponseTo="{irt}"' if irt else ''
    fmt_attr = f' Format="{fmt}"' if fmt else ''
    attr_xml = ''.join(attribute(*a) for a in attrs)
    statement = f'<saml2:AttributeStatement>{attr_xml}</saml2:AttributeStatement>' if attrs else ''
    return (
        f'<saml2p:Response xmlns:saml2p="{P}" xmlns:xs="http://www.w3.org/2001/XMLSchema" Destination="{destination}" ID="id2726404736181761939482611"'
        f'{irt_attr} IssueInstant="2026-12-05T10:00:00.123Z" Version="2.0">'
        f'<saml2:Issuer xmlns:saml2="{A}" Format="urn:oasis:names:tc:SAML:2.0:nameid-format:entity">{issuer}'
        '</saml2:Issuer>'
        + (place if sig_in == 'response' else '')
        + f'<saml2p:Status xmlns:saml2p="{P}"><saml2p:StatusCode Value="urn:oasis:names:tc:SAML:2.0:status:Success"/>'
        '</saml2p:Status>'
        f'<saml2:Assertion xmlns:saml2="{A}" ID="id27264047362281682069537577" IssueInstant="2026-12-05T10:00:00.123Z"'
        ' Version="2.0">'
        f'<saml2:Issuer xmlns:saml2="{A}" Format="urn:oasis:names:tc:SAML:2.0:nameid-format:entity">{issuer}'
        '</saml2:Issuer>'
        + (place if sig_in in ('assertion', 'both') else '')
        + f'<saml2:Subject xmlns:saml2="{A}"><saml2:NameID{fmt_attr}>{name_id}</saml2:NameID>'
        '<saml2:SubjectConfirmation Method="urn:oasis:names:tc:SAML:2.0:cm:bearer">'
        f'<saml2:SubjectConfirmationData{irt_attr} NotOnOrAfter="{bearer_until}" Recipient="{recipient}"/>'
        '</saml2:SubjectConfirmation></saml2:Subject>'
        f'<saml2:Conditions xmlns:saml2="{A}" NotBefore="2026-12-05T09:55:00.123Z" NotOnOrAfter="{until}">'
        f'<saml2:AudienceRestriction><saml2:Audience>{audience}</saml2:Audience></saml2:AudienceRestriction>'
        '</saml2:Conditions>'
        f'<saml2:AuthnStatement xmlns:saml2="{A}" AuthnInstant="2026-12-05T09:59:58.016Z"'
        ' SessionIndex="id1764928798016.1306744185" SessionNotOnOrAfter="2026-12-05T18:00:00Z">'
        '<saml2:AuthnContext><saml2:AuthnContextClassRef>'
        'urn:oasis:names:tc:SAML:2.0:ac:classes:PasswordProtectedTransport</saml2:AuthnContextClassRef>'
        f'</saml2:AuthnContext></saml2:AuthnStatement>{statement}</saml2:Assertion></saml2p:Response>')


class AnyAlgSigner(XMLSigner):
    """signxml refuses SHA-1 by default; the corpus needs SHA-1 signatures to show the verifier refusing them."""

    def check_deprecated_methods(self):
        pass


def sign(doc, key, pem, uri, sig_alg='rsa-sha256', digest='sha256', prefixes=('xs',)):
    """Signs the placeholder in `doc` over `uri` (one or a list) with exclusive c14n. signxml computes the digest
    with `prefixes` but writes no InclusiveNamespaces into an enveloped reference's transform, so it is added here
    and SignedInfo is signed again, as Okta's responses carry it (PrefixList="xs")."""
    signer = AnyAlgSigner(signature_algorithm=sig_alg, digest_algorithm=digest, c14n_algorithm=EXC)
    root = signer.sign(doc, key=key, cert=pem.decode(), reference_uri=uri,
                       inclusive_ns_prefixes=list(prefixes) or None)
    if prefixes:
        # signxml writes SignedInfo's InclusiveNamespaces as `ns0:`; Okta writes `ec:`.
        for m in root.iterfind('.//ds:CanonicalizationMethod', NS):
            for inc in m.findall('ec:InclusiveNamespaces', NS):
                m.remove(inc)
                etree.SubElement(m, f'{{{EXC}}}InclusiveNamespaces', nsmap={'ec': EXC}, PrefixList=inc.get('PrefixList'))
        for t in root.iterfind('.//ds:Transform', NS):
            if t.get('Algorithm') == EXC and t.find('ec:InclusiveNamespaces', NS) is None:
                etree.SubElement(t, f'{{{EXC}}}InclusiveNamespaces', nsmap={'ec': EXC},
                                 PrefixList=' '.join(prefixes))
        for s in root.iterfind('.//ds:Signature', NS):
            resign(s, key)
    return root


def signed_info_prefixes(sig):
    inc = sig.find('ds:SignedInfo/ds:CanonicalizationMethod/ec:InclusiveNamespaces', NS)
    return inc.get('PrefixList').split() if inc is not None else None


def resign(sig, key, hash_alg=None):
    """Signs `sig`'s SignedInfo again after it was edited, with lxml's exclusive c14n."""
    si = sig.find('ds:SignedInfo', NS)
    alg = si.find('ds:SignatureMethod', NS).get('Algorithm')
    h = hash_alg or (hashes.SHA1() if alg.endswith('rsa-sha1') else hashes.SHA256())
    c14n = etree.tostring(si, method='c14n', exclusive=True, with_comments=False,
                          inclusive_ns_prefixes=signed_info_prefixes(sig))
    sig.find('ds:SignatureValue', NS).text = base64.b64encode(key.sign(c14n, padding.PKCS1v15(), h)).decode()


def wrap76(sig):
    """Okta wraps SignatureValue and X509Certificate at 76 columns; neither is covered by a digest."""
    for t in ('ds:SignatureValue', 'ds:KeyInfo/ds:X509Data/ds:X509Certificate'):
        e = sig.find(t, NS)
        s = ''.join(e.text.split())
        e.text = '\n'.join(s[i:i + 76] for i in range(0, len(s), 76))


def parse(text):
    return etree.fromstring(text.encode() if isinstance(text, str) else text,
                            etree.XMLParser(remove_blank_text=False, remove_comments=False))


def write(name, root):
    open(path(name), 'wb').write(etree.tostring(root, xml_declaration=True, encoding='UTF-8'))


def check(name, pem, count):
    """Each signature of a fixture meant to verify must verify under signxml too, found where it is expected."""
    root = parse(open(path(name), 'rb').read())
    assert len(root.findall('.//ds:Signature', NS)) == count, name
    for location in ('./', f'./{{{A}}}Assertion/'):
        if root.find(f'{location}ds:Signature', NS) is not None:
            Verifier().verify(root, x509_cert=pem.decode(), expect_config=SignatureConfiguration(location=location))


class Verifier(XMLVerifier):
    """signxml's bundled xmldsig schema has no declaration for `ec:InclusiveNamespaces`, which Okta's responses
    carry, so its schema check is skipped; the digest and signature checks still run."""

    def validate_schema(self, signature):
        pass


ASSERTION_ID = 'id27264047362281682069537577'
RESPONSE_ID = 'id2726404736181761939482611'


def assertion_signed(key, pem, **kw):
    return sign(parse(response(**kw)), key, pem, f'#{ASSERTION_ID}')


def response_signed(key, pem, **kw):
    return sign(parse(response(sig_in='response', **kw)), key, pem, f'#{RESPONSE_ID}')


def both_signed(key, pem, **kw):
    root = assertion_signed(key, pem, sig_in='both', **kw)
    issuer = root.find('saml2:Issuer', NS)
    issuer.addnext(parse('<ds:Signature xmlns:ds="http://www.w3.org/2000/09/xmldsig#" Id="placeholder"/>'))
    return sign(root, key, pem, f'#{RESPONSE_ID}')


def evil(assertion, new_id, keep_signature):
    """An attacker's assertion: a copy with another ID and NameID, with or without the original's signature."""
    e = copy.deepcopy(assertion)
    e.set('ID', new_id)
    e.find('saml2:Subject/saml2:NameID', NS).text = 'admin@corp.example'
    if not keep_signature:
        e.remove(e.find('ds:Signature', NS))
    return e


def unsigned_copy(assertion):
    c = copy.deepcopy(assertion)
    c.remove(c.find('ds:Signature', NS))
    return c


def xsw(n):
    """Somorovsky et al., "On Breaking SAML: Be Whoever You Want to Be" (USENIX Security 2012), section 5 and figure
    6, in SAML Raider's construction: XSW1 and XSW2 wrap a signed Response, XSW3 to XSW8 a signed Assertion. Each
    names `admin@corp.example` where an unsafe verifier reads it."""
    if n in (1, 2):
        root = parse(open(path('response-signed.xml'), 'rb').read())
        sig = root.find('ds:Signature', NS)
        clone = copy.deepcopy(root)
        clone.remove(clone.find('ds:Signature', NS))
        root.set('ID', '_evil_response')
        root.find('saml2:Assertion/saml2:Subject/saml2:NameID', NS).text = 'admin@corp.example'
        if n == 1:
            sig.append(clone)  # the signed original inside the evil response's signature
        else:
            sig.addprevious(clone)  # the signed original before the signature, a detached signature
        return root
    root = parse(open(path('okta.xml'), 'rb').read())
    orig = root.find('saml2:Assertion', NS)
    if n == 3:
        orig.addprevious(evil(orig, '_evil_assertion', False))  # evil first, signed original after
    elif n == 4:
        e = evil(orig, '_evil_assertion', False)
        orig.addprevious(e)
        e.append(orig)  # the signed original inside the evil assertion
    elif n == 5:
        e = evil(orig, '_evil_assertion', True)
        orig.addprevious(e)
        root.remove(orig)
        root.append(unsigned_copy(orig))  # evil keeps the signature, the referenced copy goes last
    elif n == 6:
        e = evil(orig, '_evil_assertion', True)
        orig.addprevious(e)
        root.remove(orig)
        e.find('ds:Signature', NS).append(unsigned_copy(orig))  # the referenced copy inside the evil signature
    elif n == 7:
        ext = etree.Element(f'{{{P}}}Extensions')
        ext.append(evil(orig, '_evil_assertion', False))
        root.find('saml2:Issuer', NS).addnext(ext)  # evil in Extensions, the signed original in place
    elif n == 8:
        e = evil(orig, '_evil_assertion', True)
        orig.addprevious(e)
        root.remove(orig)
        obj = etree.SubElement(e.find('ds:Signature', NS), f'{{{DS}}}Object')
        obj.append(unsigned_copy(orig))  # the referenced copy in a ds:Object of the evil signature
    return root


def bare_subject():
    s = etree.Element(f'{{{A}}}Subject', nsmap={'saml2': A})
    etree.SubElement(s, f'{{{A}}}NameID', Format=EMAIL).text = 'admin@corp.example'
    return s


def xsw_subject(n):
    """XSW with one Assertion: an unsigned `Subject` placed before the signed one in document order, where a
    verifier that searches the document for the NameID finds it first. Every signature still verifies under
    signxml. 2: in a ds:Object of the Response's signature (signed Response); 7: in the Response's Extensions
    (signed Assertion), which the verifier takes and must read as the signed subject; 8: in a ds:Object of the
    Assertion's signature. The verifier refuses a signature with a ds:Object, so 2 and 8 are refused."""
    if n == 2:
        root = parse(open(path('response-signed.xml'), 'rb').read())
        etree.SubElement(root.find('ds:Signature', NS), f'{{{DS}}}Object').append(bare_subject())
    elif n == 7:
        root = parse(open(path('okta.xml'), 'rb').read())
        ext = etree.Element(f'{{{P}}}Extensions')
        ext.append(bare_subject())
        root.find('saml2:Issuer', NS).addnext(ext)
    else:
        root = parse(open(path('okta.xml'), 'rb').read())
        sig = root.find('saml2:Assertion/ds:Signature', NS)
        etree.SubElement(sig, f'{{{DS}}}Object').append(bare_subject())
    return root


def c14n_outputs(name):
    """lxml's exclusive c14n of each signature's SignedInfo and of what its reference digests (the parent with the
    signature removed), for the byte-for-byte test in `crate::saml`."""
    data = open(path(name), 'rb').read()
    count = len(parse(data).findall('.//ds:Signature', NS))
    stem = name.removesuffix('.xml')
    for i in range(count):
        root = parse(data)
        sig = root.findall('.//ds:Signature', NS)[i]
        si = sig.find('ds:SignedInfo', NS)
        out = etree.tostring(si, method='c14n', exclusive=True, with_comments=False,
                             inclusive_ns_prefixes=signed_info_prefixes(sig))
        open(path(f'c14n/{stem}.sig{i}.signedinfo'), 'wb').write(out)
        inc = sig.find('ds:SignedInfo/ds:Reference/ds:Transforms/ds:Transform/ec:InclusiveNamespaces', NS)
        prefixes = inc.get('PrefixList').split() if inc is not None else None
        parent = sig.getparent()
        # Removing the signature keeps its tail, as the enveloped-signature transform leaves the text around it.
        prev = sig.getprevious()
        if sig.tail:
            if prev is not None:
                prev.tail = (prev.tail or '') + sig.tail
            else:
                parent.text = (parent.text or '') + sig.tail
        parent.remove(sig)
        out = etree.tostring(parent, method='c14n', exclusive=True, with_comments=False,
                             inclusive_ns_prefixes=prefixes)
        open(path(f'c14n/{stem}.sig{i}.referenced'), 'wb').write(out)


# Exclusive c14n's harder corners, each output by lxml: default namespaces and `xmlns=""`, a prefix rebound below,
# declarations nobody uses, attributes in several namespaces, every escaped character, CDATA, a comment (dropped)
# and a PI (kept), and an InclusiveNamespaces PrefixList. (node ID, PrefixList) pairs; the Rust test lists the same.
# No case uses `#default`: libxml2 ignores it where the spec renders the default namespace, so the verifier refuses
# a PrefixList naming it rather than pick a side.
TRICKY = '''<r:root xmlns:r="urn:r" xmlns="urn:default" xmlns:unused="urn:unused" xmlns:b="urn:b" xmlns:a="urn:a" ID="t0">
  <child ID="t1" b:z="1" a:z="2" z="3" a:y="4" xml:lang="en">
    <inner xmlns="" ID="t2">text &amp; &lt;tag&gt; "q" 'a' &#13; &#9;<![CDATA[<cdata> & ]]></inner>
    <!-- dropped --><?pi dropped?>
    <r:x xmlns:r="urn:r2" ID="t3" attr="tab&#9;nl&#10;cr&#13;amp&amp;lt&lt;gt&gt;quot&quot;"><r:y/><b:w/></r:x>
  </child>
  <a:solo ID="t4"><plain xmlns="urn:other"><deeper/></plain></a:solo>
</r:root>'''
TRICKY_CASES = [('t0', None), ('t1', None), ('t2', None), ('t3', None), ('t4', None), ('t1', ['unused', 'b']),
                ('t2', ['r']), ('t4', ['r', 'unused']), ('t3', ['r', 'a'])]


def tricky():
    open(path('c14n/tricky.xml'), 'w').write(TRICKY)
    root = parse(TRICKY)
    for node_id, prefixes in TRICKY_CASES:
        node = root if root.get('ID') == node_id else root.find(f'.//*[@ID="{node_id}"]')
        out = etree.tostring(node, method='c14n', exclusive=True, with_comments=False,
                             inclusive_ns_prefixes=prefixes)
        tag = '_'.join(prefixes) if prefixes else 'none'
        open(path(f'c14n/tricky.{node_id}.{tag}'), 'wb').write(out)


def main():
    os.makedirs(path('c14n'), exist_ok=True)
    key, pem = key_and_cert('idp', 'graftyard-saml-test-idp')
    key_and_cert('other', 'graftyard-saml-test-other-idp')
    fp = x509.load_pem_x509_certificate(pem).fingerprint(hashes.SHA256()).hex()
    open(path('idp-cert.sha256'), 'w').write(fp + '\n')

    okta = assertion_signed(key, pem)
    wrap76(okta.find('.//ds:Signature', NS))
    write('okta.xml', okta)
    write('response-signed.xml', response_signed(key, pem))
    write('both-signed.xml', both_signed(key, pem))
    for f, n in (('okta.xml', 1), ('response-signed.xml', 1), ('both-signed.xml', 2)):
        check(f, pem, n)

    # Signed, and refused for one field each, so the check itself is what refuses them.
    write('bad-audience.xml', assertion_signed(key, pem, audience='https://other.example'))
    write('bad-recipient.xml', assertion_signed(key, pem, recipient='https://other.example/saml/consume'))
    write('bad-issuer.xml', assertion_signed(key, pem, issuer='http://www.okta.com/exkOTHER'))
    write('bad-destination.xml', response_signed(key, pem, destination='https://other.example/saml/consume'))
    write('no-inresponseto.xml', assertion_signed(key, pem, irt=None))
    write('long-bearer.xml', assertion_signed(key, pem, bearer_until='2026-12-05T11:30:00Z',
                                              until='2026-12-05T11:30:00Z'))
    for f in ('bad-audience.xml', 'bad-recipient.xml', 'bad-issuer.xml', 'bad-destination.xml',
              'no-inresponseto.xml', 'long-bearer.xml'):
        check(f, pem, 1)

    # Algorithms and references the verifier refuses.
    write('rsa-sha1.xml', sign(parse(response()), key, pem, f'#{ASSERTION_ID}', sig_alg='rsa-sha1'))
    write('sha1-digest.xml', sign(parse(response()), key, pem, f'#{ASSERTION_ID}', digest='sha1'))
    root = assertion_signed(key, pem)
    sig = root.find('.//ds:Signature', NS)
    xpath = etree.SubElement(sig.find('ds:SignedInfo/ds:Reference/ds:Transforms', NS), f'{{{DS}}}Transform',
                             Algorithm='http://www.w3.org/TR/1999/REC-xpath-19991116')
    etree.SubElement(xpath, f'{{{DS}}}XPath').text = 'not(ancestor-or-self::ds:Signature)'
    resign(sig, key)
    write('extra-transform.xml', root)
    write('two-references.xml',
          sign(parse(response(sig_in='response')), key, pem, [f'#{RESPONSE_ID}', f'#{ASSERTION_ID}']))

    # A NameID with a comment in it, signed with the comment: exclusive c14n without comments drops it, so the
    # signature verifies, and a verifier that reads the first text node reads `admin`.
    write('comment-signed.xml', assertion_signed(key, pem, name_id='admin<!---->-evil@corp.example'))
    check('comment-signed.xml', pem, 1)

    for n in range(1, 9):
        write(f'xsw{n}.xml', xsw(n))
    for n in (2, 7, 8):
        write(f'xsw{n}-subject.xml', xsw_subject(n))
        check(f'xsw{n}-subject.xml', pem, 1)

    # `a_saml_identity_maps_to_the_login_ghes_made_from_it`, one row each.
    logins = [
        dict(name_id='m7ya', fmt=UNSPEC, attrs=[]),
        dict(name_id='m7ya@m7y.example', attrs=[]),
        dict(name_id='M7Y\\m7yb', fmt=UNSPEC, attrs=[]),
        dict(name_id='00u1abcd', fmt=UNSPEC, attrs=[(CLAIM_EMAIL, None, 'Mona.Lisa@corp.example')]),
        dict(name_id='00u1abce', fmt=UNSPEC,
             attrs=[(CLAIM_EMAIL, None, 'x@y.example'), (CLAIM_NAME, None, 'corp\\The.Octocat')]),
        dict(name_id='00u1abcf', fmt=UNSPEC, attrs=[(CLAIM_NAME, None, 'other'), ('uid', None, 'm7yc')]),
        dict(name_id='00u1abcg', fmt=UNSPEC, attrs=[('urn:oid:0.9.2342.19200300.100.1.1', 'uid', 'm7yw')]),
        dict(name_id='The.Octocat@example.com', attrs=[('mail', None, 'zzz@example.com')]),
        dict(name_id='m7ya', fmt=UNSPEC, attrs=[('uid', None, 'zzz')]),
        dict(name_id='The!!Octocat', fmt=None, attrs=[]),
    ]
    for i, kw in enumerate(logins, 1):
        write(f'login-{i}.xml', assertion_signed(key, pem, **kw))
        check(f'login-{i}.xml', pem, 1)

    for f in ('okta.xml', 'response-signed.xml', 'both-signed.xml', 'login-7.xml', 'two-references.xml'):
        c14n_outputs(f)
    tricky()


if __name__ == '__main__':
    main()
