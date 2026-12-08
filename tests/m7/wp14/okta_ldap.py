#!/usr/bin/env python3
"""okta_ldap.py up|preflight|down <out json>: BF-86's LDAP row's Okta side (`tests/m7/results/m7-wp14-ldap-row-plan.md`,
"Okta objects"), through the management API in `okta.py`'s pattern, against Okta's LDAP Interface on the org the
operator approved (option A). Idempotent: every object is found by login or name first and reused.

- `up`: users `ldapsearch@example.com` (role READ_ONLY_ADMIN: the LDAP Interface binds only an admin),
  `ldaprow1@example.com`, `ldaprow1@example.net` and `ldaprow2@example.com` (suspended), ACTIVE with generated
  passwords and no email, in group `graftyard-ldap`. Refuses before creating anything when the new users would pass
  the org's 10-user cap. Writes <out> (0600): {host, base, bind_dn, users: {name: {login, password}}}, and
  <out>.search (0600), the search user's password alone, for `manage_amp secrets set`'s value_file.
- `policy`: the LDAP Interface app moved off the org's default "Any two factors" (which no password bind meets) to
  `graftyard-ldap password`, whose one ALLOW rule is the password alone for group `graftyard-ldap` only and whose
  catch-all denies, so no one else binds with a password alone; read back. `down` puts the app back and deletes it.
- `preflight` (case L0): from the orb with ldap3 over LDAPS (CERT_REQUIRED, TLS 1.2 or later): the search user binds,
  `(uid=ldaprow1@example.com)` under the base finds exactly one entry with that uid, and ldaprow1's own bind is 0.
  Also reports ldaprow2's bind result (suspended in Okta; its right password, so not a failed attempt).
  No wrong password is tried.
- `down`: the app back on its policy from before and the row's policy deleted; the four users deactivated and deleted (their admin role goes with them), the group deleted, the active
  count read back.

Prints names, ids, DNs and result codes only: never OKTA_API_TOKEN or a password.
"""
import json, os, ssl, sys

sys.path.insert(0, os.path.dirname(__file__))
from okta import call, must, password  # noqa: E402

ORG_SUB = "integrator-9129834"
HOST = f"{ORG_SUB}.ldap.okta.com"
ROOT = f"dc={ORG_SUB},dc=okta,dc=com"
BASE = f"ou=users,{ROOT}"
GROUP = "graftyard-ldap"
PNAME = "graftyard-ldap password"
USERS = {"ldapsearch": "ldapsearch@example.com", "ldaprow1": "ldaprow1@example.com",
         "ldaprow1net": "ldaprow1@example.net", "ldaprow2": "ldaprow2@example.com"}
CAP = 10


def dn(login):
    return f"uid={login},{BASE}"


def find(login):
    found = must(f"find {login}", call("GET", f"/api/v1/users?search=profile.login+eq+%22{login}%22"))
    return found[0] if found else None


def live():
    return [u for u in must("users", call("GET", "/api/v1/users?limit=200")) if u["status"] != "DEPROVISIONED"]


def up(out):
    old = json.load(open(out)) if os.path.exists(out) else {}
    have = live()
    new = [n for n, l in USERS.items() if not any(u["profile"]["login"] == l for u in have)]
    print(f"org users not deprovisioned: {len(have)}; this row adds {len(new)}")
    if len(have) + len(new) > CAP:
        sys.exit(f"FAIL {len(have)} + {len(new)} passes the org's {CAP}-user cap")
    users, ids = {}, {}
    for name, login in USERS.items():
        pw = old.get("users", {}).get(name, {}).get("password") or password()
        profile = {"login": login, "email": login, "firstName": name, "lastName": "row"}
        u = find(login)
        if u:
            if name not in old.get("users", {}):
                must(f"password {name}", call("PUT", f"/api/v1/users/{u['id']}", {"profile": profile, "credentials": {"password": {"value": pw}}}))
            print(f"user {name}: kept {u['id']} {u['status']}")
        else:
            u = must(f"create {name}", call("POST", "/api/v1/users?activate=true", {"profile": profile, "credentials": {"password": {"value": pw}}}))
            print(f"user {name}: created {u['id']} {u['status']}")
        ids[name] = u
        users[name] = {"login": login, "password": pw}
        # The file first, so a password set above is never lost if a later step fails.
        fd = os.open(out, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w") as f:
            json.dump({"host": HOST, "base": BASE, "bind_dn": dn(USERS["ldapsearch"]), "users": users}, f, indent=1)
    fd = os.open(out + ".search", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(users["ldapsearch"]["password"])

    s = ids["ldapsearch"]
    roles = must("roles", call("GET", f"/api/v1/users/{s['id']}/roles"))
    if not any(r.get("type") == "READ_ONLY_ADMIN" for r in roles):
        must("role", call("POST", f"/api/v1/users/{s['id']}/roles", {"type": "READ_ONLY_ADMIN"}))
    print("ldapsearch: READ_ONLY_ADMIN")

    g = must("find group", call("GET", f"/api/v1/groups?q={GROUP}"))
    g = next((x for x in g if x["profile"]["name"] == GROUP), None) or must("create group", call("POST", "/api/v1/groups", {"profile": {"name": GROUP, "description": "BF-86's LDAP row"}}))
    for u in ids.values():
        must("group member", call("PUT", f"/api/v1/groups/{g['id']}/users/{u['id']}"))
    print(f"group {GROUP}: {g['id']}, 4 members")

    u2 = find(USERS["ldaprow2"])
    if u2["status"] != "SUSPENDED":
        must("suspend ldaprow2", call("POST", f"/api/v1/users/{u2['id']}/lifecycle/suspend"))
    print(f"ldaprow2: {find(USERS['ldaprow2'])['status']}")


def ldap_app():
    apps = must("find LDAP app", call("GET", "/api/v1/apps?filter=name+eq+%22ldap_interface%22"))
    return apps[0] if apps else None


def policy_named(name):
    return next((x for x in must("policies", call("GET", "/api/v1/policies?type=ACCESS_POLICY")) if x["name"] == name), None)


def policy(out):
    """The lead's condition of 2026-12-08: the LDAP Interface app on a policy whose password-only rule covers group
    `graftyard-ldap` alone, with every other caller refused by the catch-all. `graftyard-row password` covers Everyone,
    so the row makes its own. Writes the app's policy before the change to <out>.policy, for `down`."""
    app = ldap_app()
    if not app:
        sys.exit("FAIL no LDAP Interface app (the console step)")
    before = app["_links"]["accessPolicy"]["href"].rsplit("/", 1)[-1]
    if not os.path.exists(out + ".policy"):
        with open(out + ".policy", "w") as f:
            f.write(before)
    g = next((x for x in must("find group", call("GET", f"/api/v1/groups?q={GROUP}")) if x["profile"]["name"] == GROUP), None)
    pol = policy_named(PNAME) or must("create policy", call("POST", "/api/v1/policies", {
        "type": "ACCESS_POLICY", "name": PNAME, "description": f"BF-86's LDAP row: the password alone, group {GROUP} only"}))
    rule = {"type": "ACCESS_POLICY", "name": "password", "priority": 0,
            "conditions": {"people": {"groups": {"include": [g["id"]]}}},
            "actions": {"appSignOn": {"access": "ALLOW", "verificationMethod": {"type": "ASSURANCE", "factorMode": "1FA",
                        "reauthenticateIn": "PT2H", "constraints": [{"knowledge": {"types": ["password"]}}]}}}}
    rs = must("rules", call("GET", f"/api/v1/policies/{pol['id']}/rules"))
    mine = next((r for r in rs if r["name"] == "password"), None)
    must("rule", call("PUT", f"/api/v1/policies/{pol['id']}/rules/{mine['id']}", rule) if mine else call("POST", f"/api/v1/policies/{pol['id']}/rules", rule))
    catch = next(r for r in must("rules", call("GET", f"/api/v1/policies/{pol['id']}/rules")) if r.get("system"))
    catch["actions"]["appSignOn"]["access"] = "DENY"
    must("catch-all deny", call("PUT", f"/api/v1/policies/{pol['id']}/rules/{catch['id']}", catch))
    must("app policy", call("PUT", f"/api/v1/apps/{app['id']}/policies/{pol['id']}"))
    readback(g["id"])


def readback(gid=None):
    """The app's policy and each rule's people, access and factor mode; with `gid`, exits 1 unless every ALLOW rule
    is limited to that group alone."""
    app = ldap_app()
    pid = app["_links"]["accessPolicy"]["href"].rsplit("/", 1)[-1]
    p = must("policy", call("GET", f"/api/v1/policies/{pid}"))
    print(f"LDAP Interface app {app['id']}: policy {pid} \"{p['name']}\"")
    for r in must("rules", call("GET", f"/api/v1/policies/{pid}/rules")):
        a = r["actions"]["appSignOn"]
        print(f"  rule \"{r['name']}\" priority {r['priority']}: people {json.dumps((r.get('conditions') or {}).get('people'))}, "
              f"{a['access']} {a.get('verificationMethod', {}).get('factorMode')}")
    if gid is not None:
        rs = must("rules", call("GET", f"/api/v1/policies/{pid}/rules"))
        allow = [r for r in rs if r["actions"]["appSignOn"]["access"] == "ALLOW"]
        scoped = all(((r.get("conditions") or {}).get("people") or {}).get("groups", {}).get("include") == [gid] for r in allow)
        print(f"  every ALLOW rule limited to group {GROUP} ({gid}) alone: {scoped}")
        if p["name"] != PNAME or not allow or not scoped:
            sys.exit(1)


def bind(ldap3, server, login, pw):
    c = ldap3.Connection(server, user=dn(login), password=pw, receive_timeout=30)
    ok = c.bind()
    return c, ok, c.result.get("result"), c.result.get("description")


def preflight(out):
    import ldap3  # uv run --with ldap3
    row = json.load(open(out))
    u = row["users"]
    tls = ldap3.Tls(validate=ssl.CERT_REQUIRED, version=ssl.PROTOCOL_TLS_CLIENT)
    server = ldap3.Server(HOST, port=636, use_ssl=True, tls=tls, get_info="NO_INFO", connect_timeout=15)
    bad = 0
    c, ok, code, desc = bind(ldap3, server, u["ldapsearch"]["login"], u["ldapsearch"]["password"])
    print(f"L0 search user bind ({dn(u['ldapsearch']['login'])}): {code} {desc}; TLS {c.socket.version() if c.socket else '-'}")
    if not ok:
        sys.exit(1)
    c.search(BASE, "(uid=ldaprow1@example.com)", attributes=["uid"], size_limit=2)
    hits = [(e.entry_dn, str(e.uid)) for e in c.entries]
    print(f"L0 search (uid=ldaprow1@example.com) under {BASE}: {c.result.get('result')} {c.result.get('description')}, entries {hits}")
    if [h for h in hits if h[1].lower() == "ldaprow1@example.com"] != hits or len(hits) != 1:
        bad += 1
    c.search(BASE, "(uid=ldaprow1@example.net)", attributes=["uid"], size_limit=2)
    print(f"L0 search (uid=ldaprow1@example.net): entries {[(e.entry_dn, str(e.uid)) for e in c.entries]}")
    c.unbind()
    c, ok, code, desc = bind(ldap3, server, u["ldaprow1"]["login"], u["ldaprow1"]["password"])
    print(f"L0 ldaprow1 bind: {code} {desc}")
    bad += not ok
    c.unbind()
    c, ok, code, desc = bind(ldap3, server, u["ldaprow2"]["login"], u["ldaprow2"]["password"])
    print(f"L0 ldaprow2 (suspended in Okta) bind with its right password: {code} {desc} {(c.result.get('message') or '')[:160]!r}")
    bad += ok
    c.unbind()
    print(f"PREFLIGHT {'ok' if not bad else 'FAIL'}")
    sys.exit(1 if bad else 0)


def down(out):
    # The app back on its policy from before (the org's "Any two factors"), then the row's policy deleted.
    app = ldap_app()
    if app and os.path.exists(out + ".policy"):
        before = open(out + ".policy").read().strip()
        must("app policy back", call("PUT", f"/api/v1/apps/{app['id']}/policies/{before}"))
        readback()
        os.remove(out + ".policy")
    pol = policy_named(PNAME)
    if pol:
        must("delete policy", call("DELETE", f"/api/v1/policies/{pol['id']}"), 200, 204, 404)
        print(f"policy {PNAME}: deleted")
    for name, login in USERS.items():
        u = find(login)
        if u:  # the first DELETE deactivates, the second deletes
            must(f"deactivate {name}", call("DELETE", f"/api/v1/users/{u['id']}"), 200, 204, 404)
            must(f"delete {name}", call("DELETE", f"/api/v1/users/{u['id']}"), 200, 204, 404)
            print(f"user {name}: deleted")
    g = next((x for x in must("find group", call("GET", f"/api/v1/groups?q={GROUP}")) if x["profile"]["name"] == GROUP), None)
    if g:
        must("delete group", call("DELETE", f"/api/v1/groups/{g['id']}"), 200, 204, 404)
        print(f"group {GROUP}: deleted")
    left = [n for n, l in USERS.items() if find(l)]
    print(f"org users not deprovisioned: {len(live())}; row users left: {left or 'none'}")
    for p in (out, out + ".search"):
        if os.path.exists(p):
            os.remove(p)
    sys.exit(1 if left else 0)


{"up": up, "policy": policy, "readback": lambda _: readback(next(x["id"] for x in must("group", call("GET", f"/api/v1/groups?q={GROUP}")) if x["profile"]["name"] == GROUP)), "preflight": preflight, "down": down}[sys.argv[1]](sys.argv[2])
