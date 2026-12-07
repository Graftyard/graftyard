#!/usr/bin/env python3
"""ldapbed's directory (`run.sh`): writes GLAuth's config under <dir>, a plain listener (StartTLS on, with the bed's
server certificate) and an LDAPS one on loopback, and prints nothing secret. Its users, under base dc=example,dc=com:

- `search` (group svc): the search user, whose password the site admin sets; only it may search.
- `ldapnew` (group people): no account here before its first sign-in.
- `alice` (group people): the seeded user, whose directory password differs from her built-in one.
- `dup` twice, in groups people and staff: two entries with one uid.
- `alice@corp` (group staff): another entry whose uid normalizes to `alice` (`Login::from_idp`).

    python3 tests/ldapbed/directory.py <dir> <ldap port> <ldaps port>
"""
import hashlib
import sys

d, lp, lsp = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
PASSWORDS = {"search": "search pass", "ldapnew": "ldapnew's pass", "alice": "alice's directory pass",
             "dup": "dup pass", "alice@corp": "corp pass"}
USERS = [("search", 5501), ("ldapnew", 5502), ("alice", 5502), ("dup", 5502), ("dup", 5503), ("alice@corp", 5503)]
GROUPS = [("svc", 5501), ("people", 5502), ("staff", 5503)]
sha = lambda p: hashlib.sha256(p.encode()).hexdigest()
out = [f'''[ldap]
  enabled = true
  listen = "127.0.0.1:{lp}"
  tls = true
  tlsCertPath = "{d}/srv.pem"
  tlsKeyPath = "{d}/srv.key"
[ldaps]
  enabled = true
  listen = "127.0.0.1:{lsp}"
  cert = "{d}/srv.pem"
  key = "{d}/srv.key"
[backend]
  datastore = "config"
  baseDN = "dc=example,dc=com"
[behaviors]
  IgnoreCapabilities = false
''']
for i, (name, group) in enumerate(USERS):
    out.append(f'''[[users]]
  name = "{name}"
  uidnumber = {6000 + i}
  primarygroup = {group}
  passsha256 = "{sha(PASSWORDS[name])}"
''')
    if name == "search":
        out.append('''  [[users.capabilities]]
    action = "search"
    object = "*"
''')
for name, gid in GROUPS:
    out.append(f'[[groups]]\n  name = "{name}"\n  gidnumber = {gid}\n')
open(f"{d}/glauth.cfg", "w").write("".join(out))
