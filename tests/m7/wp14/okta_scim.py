#!/usr/bin/env python3
"""okta_scim.py up|assign|unassign|rename|down <edge host> <out json>: BF-86's SCIM row's Okta side
(`tests/m7/results/m7-wp14-scim-row-plan.md`, "Okta setup"), through the management API in `okta.py`'s pattern, on
the org the operator approved for BF-86. Idempotent: every object is found by name first and reused.

- `up`: users `scimrow1` and `scimrow2` (logins `<name>@example.com`, ACTIVE, generated passwords, no email; with the
  SAML row's four, 6 of the org's 10; scimrow2's `username` attribute is `scimjit`, a login SCIM never provisions), the group `graftyard-scim`, and the SAML 2.0 app `graftyard-scim` with
  `graftyard-row`'s settings and its password-only sign-on policy. No user or group is assigned: S3 assigns scimrow1
  once provisioning is on. Okta's API cannot turn provisioning on for a custom app (the plan's open point; Okta
  answers 400 "Provisioning is not supported" to `/features`), so `up` ends by checking whether it is on and printing
  the console values when it is not. Refuses before creating anything when 2 more users would pass the org's cap.
- `assign` / `unassign` [user]: scimrow1 (or the user named) assigned to the app, or removed (S3, S5, S7, S8). `rename`: scimrow1's family name
  set to a new value (S6). `down`: the app deactivated and deleted (kept with KEEP_APP=1), both users deactivated and deleted, the group
  deleted, then the active count read back.

Writes <out> (0600): `saml.spec.mjs`'s SAML_IDP shape (sso_url, issuer, certificate_pem, users) plus app_id. Prints
names, ids and statuses only: never OKTA_API_TOKEN or a password.
"""
import json, os, sys

sys.path.insert(0, os.path.dirname(__file__))
from okta import call, must, password  # noqa: E402

import base64, hashlib, re  # noqa: E402

NAME = "graftyard-scim"
USERS = ("scimrow1", "scimrow2")
# The `username` attribute each sends (nickName): scimrow2's names `scimjit`, a login SCIM never provisions (S5).
NICK = {"scimrow1": "scimrow1", "scimrow2": "scimjit"}
CAP = 10


def user(name):
    found = must(f"find {name}", call("GET", f"/api/v1/users?search=profile.login+eq+%22{name}%40example.com%22"))
    return found[0] if found else None


def app_of():
    apps = must("find app", call("GET", f"/api/v1/apps?q={NAME}"))
    return next((a for a in apps if a["label"] == NAME and a["signOnMode"] == "SAML_2_0"), None)


def up(host, out):
    old = json.load(open(out)) if os.path.exists(out) else {}
    live = [u for u in must("users", call("GET", "/api/v1/users?limit=200")) if u["status"] != "DEPROVISIONED"]
    new = [n for n in USERS if not any(u["profile"]["login"] == f"{n}@example.com" for u in live)]
    print(f"org users not deprovisioned: {len(live)}; this row adds {len(new)}")
    if len(live) + len(new) > CAP:
        sys.exit(f"FAIL {len(live)} + {len(new)} passes the org's {CAP}-user cap")
    users, ids = {}, []
    for name in USERS:
        login = f"{name}@example.com"
        pw = old.get("users", {}).get(name, {}).get("password") or password()
        profile = {"login": login, "email": login, "firstName": name, "lastName": "row", "nickName": NICK[name]}
        u = user(name)
        if u:
            must(f"profile {name}", call("POST", f"/api/v1/users/{u['id']}", {"profile": profile}))
            if name not in old.get("users", {}):
                must(f"password {name}", call("PUT", f"/api/v1/users/{u['id']}", {"profile": profile, "credentials": {"password": {"value": pw}}}))
            print(f"user {name}: kept {u['id']} {u['status']}")
        else:
            u = must(f"create {name}", call("POST", "/api/v1/users?activate=true", {"profile": profile, "credentials": {"password": {"value": pw}}}))
            print(f"user {name}: created {u['id']} {u['status']}")
        ids.append(u["id"])
        users[name] = {"login": login, "password": pw}
    fd = os.open(out, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        json.dump(dict(old, users=users), f, indent=1)

    g = must("find group", call("GET", f"/api/v1/groups?q={NAME}"))
    g = next((x for x in g if x["profile"]["name"] == NAME), None) or must("create group", call("POST", "/api/v1/groups", {"profile": {"name": NAME, "description": "BF-86's SCIM row"}}))
    for i in ids:
        must("group member", call("PUT", f"/api/v1/groups/{g['id']}/users/{i}"))
    print(f"group {NAME}: {g['id']}, 2 members")

    pols = must("access policies", call("GET", "/api/v1/policies?type=ACCESS_POLICY"))
    ap = next((x for x in pols if x["name"] == "graftyard-row password"), None)
    if not ap:
        sys.exit("FAIL no `graftyard-row password` policy (okta.py makes it)")

    sign_on = {"defaultRelayState": "", "ssoAcsUrl": f"https://{host}/saml/consume", "idpIssuer": "http://www.okta.com/${org.externalKey}",
               "audience": f"https://{host}", "recipient": f"https://{host}/saml/consume", "destination": f"https://{host}/saml/consume",
               "subjectNameIdTemplate": "${user.userName}", "subjectNameIdFormat": "urn:oasis:names:tc:SAML:1.1:nameid-format:unspecified",
               "responseSigned": True, "assertionSigned": True, "signatureAlgorithm": "RSA_SHA256", "digestAlgorithm": "SHA256",
               "honorForceAuthn": True, "authnContextClassRef": "urn:oasis:names:tc:SAML:2.0:ac:classes:PasswordProtectedTransport",
               "requestCompressed": False, "allowMultipleAcsEndpoints": False, "acsEndpoints": [],
               "attributeStatements": [{"type": "EXPRESSION", "name": "username",
                                        "namespace": "urn:oasis:names:tc:SAML:2.0:attrname-format:unspecified", "values": ["user.nickName"]}]}
    body = {"label": NAME, "signOnMode": "SAML_2_0", "visibility": {"autoSubmitToolbar": False, "hide": {"iOS": False, "web": False}},
            "settings": {"signOn": sign_on},
            "credentials": {"userNameTemplate": {"template": '${fn:substringBefore(source.login, "@")}', "type": "CUSTOM"}}}
    app = app_of()
    if app:
        body["name"] = app["name"]
        app = must("update app", call("PUT", f"/api/v1/apps/{app['id']}", body))
        print(f"app {NAME}: kept {app['id']} {app['status']}")
    else:
        app = must("create app", call("POST", "/api/v1/apps", body))
        print(f"app {NAME}: created {app['id']} {app['status']}")
    must("app policy", call("PUT", f"/api/v1/apps/{app['id']}/policies/{ap['id']}"))

    s, md = call("GET", f"/api/v1/apps/{app['id']}/sso/saml/metadata", accept="application/xml")
    if s != 200:
        sys.exit(f"FAIL metadata: {s}")
    sso = re.search(r'<md:SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect" Location="([^"]+)"', md).group(1)
    issuer = re.search(r'entityID="([^"]+)"', md).group(1)
    cert = re.search(r"<ds:X509Certificate>([^<]+)</ds:X509Certificate>", md).group(1).replace("\n", "").strip()
    pem = "-----BEGIN CERTIFICATE-----\n" + "\n".join(cert[i:i + 64] for i in range(0, len(cert), 64)) + "\n-----END CERTIFICATE-----\n"
    fp = hashlib.sha256(base64.b64decode(cert)).hexdigest()
    fd = os.open(out, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        json.dump({"sso_url": sso, "issuer": issuer, "certificate_pem": pem, "users": users, "app_id": app["id"],
                   "group_id": g["id"], "certificate_sha256": fp}, f, indent=1)
    print(f"metadata: issuer {issuer}, sso {sso}, certificate DER SHA-256 {fp}")
    print(f"provisioning: {provisioning(app['id'])}")


def provisioning(app_id):
    """`on` when Okta lists the app's provisioning features with To App's create on, else what Okta said."""
    s, d = call("GET", f"/api/v1/apps/{app_id}/features")
    if s != 200:
        return f"off ({s} {[c.get('errorSummary') for c in d.get('errorCauses', [])] if isinstance(d, dict) else d})"
    up_ = next((x for x in d if x.get("name") == "USER_PROVISIONING"), None)
    if not up_ or up_.get("status") != "ENABLED":
        return f"off (features {[x.get('name') for x in d]})"
    c = up_.get("capabilities", {})
    return "on: create {} update {} deactivate {}".format(
        c.get("create", {}).get("lifecycleCreate", {}).get("status"), c.get("update", {}).get("profile", {}).get("status"),
        c.get("update", {}).get("lifecycleDeactivate", {}).get("status"))


def main():
    op, host, out = sys.argv[1], sys.argv[2], sys.argv[3]
    if op == "up":
        return up(host, out)
    app = app_of()
    who = sys.argv[4] if op in ("assign", "unassign") and len(sys.argv) > 4 else "scimrow1"
    u1 = user(who)
    if op == "status":
        print(f"provisioning: {provisioning(app['id'])}" if app else "no app")
    elif op == "assign":
        must("assign", call("POST", f"/api/v1/apps/{app['id']}/users", {"id": u1["id"], "scope": "USER"}))
        print(f"{who} assigned to {NAME}")
    elif op == "unassign":
        must("unassign", call("DELETE", f"/api/v1/apps/{app['id']}/users/{u1['id']}"), 200, 204, 404)
        print(f"{who} unassigned from {NAME}")
    elif op == "rename":
        p = dict(u1["profile"], lastName=sys.argv[4])
        must("rename", call("POST", f"/api/v1/users/{u1['id']}", {"profile": p}))
        print(f"scimrow1's family name now {sys.argv[4]}")
    elif op == "down":
        if app and os.environ.get("KEEP_APP") == "1":
            print(f"app {NAME}: kept {app['id']} (KEEP_APP)")
        elif app:
            must("deactivate app", call("POST", f"/api/v1/apps/{app['id']}/lifecycle/deactivate"), 200, 204)
            must("delete app", call("DELETE", f"/api/v1/apps/{app['id']}"), 200, 204, 404)
            print(f"app {NAME}: deleted")
        for n in USERS:
            u = user(n)
            if u:  # the first DELETE deactivates, the second deletes
                must(f"deactivate {n}", call("DELETE", f"/api/v1/users/{u['id']}"), 200, 204, 404)
                must(f"delete {n}", call("DELETE", f"/api/v1/users/{u['id']}"), 200, 204, 404)
                print(f"user {n}: deleted")
        g = next((x for x in must("find group", call("GET", f"/api/v1/groups?q={NAME}")) if x["profile"]["name"] == NAME), None)
        if g:
            must("delete group", call("DELETE", f"/api/v1/groups/{g['id']}"), 200, 204, 404)
            print(f"group {NAME}: deleted")
        live = [u for u in must("users", call("GET", "/api/v1/users?limit=200")) if u["status"] != "DEPROVISIONED"]
        left = [x for x in USERS if user(x)]
        kept = os.environ.get("KEEP_APP") == "1"
        print(f"org users not deprovisioned: {len(live)}; row users left: {left or 'none'}; app left: {bool(app_of())}")
        if left or (app_of() and not kept):
            sys.exit(1)
    else:
        sys.exit(f"unknown op {op}")


main()
