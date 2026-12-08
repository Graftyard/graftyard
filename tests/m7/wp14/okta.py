#!/usr/bin/env python3
"""okta.py <edge host> <out json>: BF-86's SAML row's Okta side (`tests/m7/results/m7-wp14-saml-row-plan.md`, "Setup"),
through the Okta management API instead of the admin console, on the operator's Integrator Free org
(`FRAME.md`, "Operator decision, 2026-12-06, BF-62's full row, G12, F309's time, Okta and F329"). Idempotent: every
object is found by name first and reused.

- Users `samlrow1`, `samlrow2` and `alice` (logins `<name>@example.com`, so Okta's "username prefix" is the name),
  ACTIVE with a generated password and no activation email. `nickName` carries what the app's `username` attribute
  sends: the name, except samlrow2's, which is `samlrow1` (case 6). A password already in <out> is kept.
- Group `graftyard-row` holding the three.
- Authenticator enrollment: the org's default, checked to require the password alone (Okta refuses a policy that
  allows nothing else).
- App sign-on policy `graftyard-row password`: one factor, the password. The org's default, "Any two factors",
  requires a phishing-resistant device-bound factor, which a test user cannot have.
- SAML 2.0 app `graftyard-row`: ACS `https://<host>/saml/consume`, audience `https://<host>`, NameID unspecified with
  the username prefix, response and assertion signed RSA-SHA256, attribute `username` = `user.nickName`; the
  policy above; the group assigned.

Writes <out> (0600): `saml.spec.mjs`'s SAML_IDP (sso_url, issuer, certificate_pem, embed_link, users {login, password}),
plus app_id and the metadata's SHA-256. Prints names, ids and statuses only: never OKTA_API_TOKEN or a password.
"""
import base64, hashlib, json, os, re, secrets, string, sys, urllib.error, urllib.request

ORG = os.environ.get("OKTA_ORG", "https://integrator-9129834.okta.com")
H = {"Authorization": "SSWS " + os.environ["OKTA_API_TOKEN"], "Accept": "application/json", "Content-Type": "application/json"}
NAME = "graftyard-row"
USERS = {"samlrow1": "samlrow1", "samlrow2": "samlrow1", "alice": "alice"}  # name -> the `username` attribute


def call(method, path, body=None, accept=None):
    h = dict(H, **({"Accept": accept} if accept else {}))
    req = urllib.request.Request(ORG + path, method=method, headers=h, data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            t = r.read().decode()
            return r.status, (t if accept else (json.loads(t) if t else None))
    except urllib.error.HTTPError as e:
        t = e.read().decode()
        try:
            d = json.loads(t)
        except ValueError:
            d = t[:300]
        return e.code, d


def must(what, r, *ok):
    s, d = r
    if s not in (ok or (200, 201, 204)):
        summary = d.get("errorSummary") if isinstance(d, dict) else d
        causes = [c.get("errorSummary") for c in d.get("errorCauses", [])] if isinstance(d, dict) else []
        sys.exit(f"FAIL {what}: {s} {summary} {causes}")
    return d


def password():
    a = string.ascii_letters + string.digits
    while True:
        p = "".join(secrets.choice(a) for _ in range(24))
        if any(c.islower() for c in p) and any(c.isupper() for c in p) and any(c.isdigit() for c in p):
            return p


def main():
    host, out = sys.argv[1], sys.argv[2]
    old = json.load(open(out)) if os.path.exists(out) else {}
    users, ids = {}, []
    for name, attr in USERS.items():
        login = f"{name}@example.com"
        pw = old.get("users", {}).get(name, {}).get("password") or password()
        found = must(f"find {name}", call("GET", f"/api/v1/users?search=profile.login+eq+%22{login}%22"))
        profile = {"login": login, "email": login, "firstName": name, "lastName": "row", "nickName": attr}
        if found:
            u = found[0]
            must(f"profile {name}", call("POST", f"/api/v1/users/{u['id']}", {"profile": profile}))
            if name not in old.get("users", {}):  # a user from an earlier run whose password this file lost
                must(f"password {name}", call("PUT", f"/api/v1/users/{u['id']}", {"profile": profile, "credentials": {"password": {"value": pw}}}))
            print(f"user {name}: kept {u['id']} {u['status']}")
        else:
            u = must(f"create {name}", call("POST", "/api/v1/users?activate=true", {"profile": profile, "credentials": {"password": {"value": pw}}}))
            print(f"user {name}: created {u['id']} {u['status']}")
        ids.append(u["id"])
        users[name] = {"login": login, "password": pw}
    # The file first, so a password set above is never lost if a later step fails.
    fd = os.open(out, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        json.dump(dict(old, users=users), f, indent=1)

    g = must("find group", call("GET", f"/api/v1/groups?q={NAME}"))
    g = next((x for x in g if x["profile"]["name"] == NAME), None) or must("create group", call("POST", "/api/v1/groups", {"profile": {"name": NAME, "description": "BF-86's SAML row"}}))
    for i in ids:
        must("group member", call("PUT", f"/api/v1/groups/{g['id']}/users/{i}"))
    print(f"group {NAME}: {g['id']}, 3 members")

    # Authenticator enrollment stays the org's default (password required, Okta Verify and WebAuthn optional): Okta
    # refuses a policy that allows the password alone ("enable at least one other multifactor authenticator"). The
    # optional ones show as a skippable screen, which `saml.spec.mjs`'s `idpSignIn` skips.
    pols = must("enroll policies", call("GET", "/api/v1/policies?type=MFA_ENROLL"))
    d = next(x for x in pols if x.get("system"))
    req = [a["key"] for a in d["settings"]["authenticators"] if a["enroll"]["self"] == "REQUIRED"]
    print(f"enroll policy: the default {d['id']}, required {req}")
    if req != ["okta_password"]:
        sys.exit(f"FAIL the default enrollment policy requires {req}, not the password alone")

    # App sign-on: one factor, the password.
    pols = must("access policies", call("GET", "/api/v1/policies?type=ACCESS_POLICY"))
    pname = f"{NAME} password"
    ap = next((x for x in pols if x["name"] == pname), None) or must("access policy", call("POST", "/api/v1/policies", {
        "type": "ACCESS_POLICY", "name": pname, "description": "BF-86's SAML row: the password alone"}))
    rule = {"type": "ACCESS_POLICY", "name": "password", "priority": 0, "actions": {"appSignOn": {"access": "ALLOW",
            "verificationMethod": {"type": "ASSURANCE", "factorMode": "1FA", "reauthenticateIn": "PT2H",
                                   "constraints": [{"knowledge": {"types": ["password"]}}]}}}}
    rs = must("access rules", call("GET", f"/api/v1/policies/{ap['id']}/rules"))
    mine = next((r for r in rs if r["name"] == "password"), None)
    must("access rule", call("PUT", f"/api/v1/policies/{ap['id']}/rules/{mine['id']}", rule) if mine else call("POST", f"/api/v1/policies/{ap['id']}/rules", rule))
    print(f"access policy {pname}: {ap['id']}, 1FA password")

    sign_on = {"defaultRelayState": "", "ssoAcsUrl": f"https://{host}/saml/consume", "idpIssuer": "http://www.okta.com/${org.externalKey}",
               "audience": f"https://{host}", "recipient": f"https://{host}/saml/consume", "destination": f"https://{host}/saml/consume",
               "subjectNameIdTemplate": "${user.userName}", "subjectNameIdFormat": "urn:oasis:names:tc:SAML:1.1:nameid-format:unspecified",
               "responseSigned": True, "assertionSigned": True, "signatureAlgorithm": "RSA_SHA256", "digestAlgorithm": "SHA256",
               "honorForceAuthn": True, "authnContextClassRef": "urn:oasis:names:tc:SAML:2.0:ac:classes:PasswordProtectedTransport",
               "requestCompressed": False, "allowMultipleAcsEndpoints": False, "acsEndpoints": [],
               "attributeStatements": [{"type": "EXPRESSION", "name": "username",
                                        "namespace": "urn:oasis:names:tc:SAML:2.0:attrname-format:unspecified", "values": ["user.nickName"]}]}
    app_body = {"label": NAME, "signOnMode": "SAML_2_0", "visibility": {"autoSubmitToolbar": False, "hide": {"iOS": False, "web": False}},
                "settings": {"signOn": sign_on},
                "credentials": {"userNameTemplate": {"template": '${fn:substringBefore(source.login, "@")}', "type": "CUSTOM"}}}
    apps = must("find app", call("GET", f"/api/v1/apps?q={NAME}"))
    app = next((a for a in apps if a["label"] == NAME and a["signOnMode"] == "SAML_2_0"), None)
    if app:
        app_body["name"] = app["name"]
        app = must("update app", call("PUT", f"/api/v1/apps/{app['id']}", app_body))
        print(f"app {NAME}: kept {app['id']} {app['status']}")
    else:
        app = must("create app", call("POST", "/api/v1/apps", app_body))
        print(f"app {NAME}: created {app['id']} {app['status']}")
    must("app policy", call("PUT", f"/api/v1/apps/{app['id']}/policies/{ap['id']}"))
    must("assign group", call("PUT", f"/api/v1/apps/{app['id']}/groups/{g['id']}", {}))
    app = must("read app", call("GET", f"/api/v1/apps/{app['id']}"))
    print(f"app policy: {app['_links'].get('accessPolicy', {}).get('href', '').rsplit('/', 1)[-1]}; group assigned")

    s, md = call("GET", f"/api/v1/apps/{app['id']}/sso/saml/metadata", accept="application/xml")
    if s != 200:
        sys.exit(f"FAIL metadata: {s}")
    sso = re.search(r'<md:SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect" Location="([^"]+)"', md).group(1)
    issuer = re.search(r'entityID="([^"]+)"', md).group(1)
    cert = re.search(r"<ds:X509Certificate>([^<]+)</ds:X509Certificate>", md).group(1).replace("\n", "").strip()
    pem = "-----BEGIN CERTIFICATE-----\n" + "\n".join(cert[i:i + 64] for i in range(0, len(cert), 64)) + "\n-----END CERTIFICATE-----\n"
    embed = next(l["href"] for l in app["_links"]["appLinks"])
    fp = hashlib.sha256(base64.b64decode(cert)).hexdigest()
    fd = os.open(out, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        json.dump({"sso_url": sso, "issuer": issuer, "certificate_pem": pem, "embed_link": embed, "users": users,
                   "app_id": app["id"], "metadata_sha256": hashlib.sha256(md.encode()).hexdigest(),
                   "certificate_sha256": fp}, f, indent=1)
    print(f"metadata: issuer {issuer}, sso {sso}, certificate DER SHA-256 {fp}")
    print(f"embed link: {embed}")


if __name__ == "__main__":  # okta_scim.py imports call, must and password
    main()
