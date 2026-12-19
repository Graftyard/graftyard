"""The production guard (`tests/fanout/prodguard.py`) on every teardown, sweep and hosted driver that takes its prefix,
host or secret names from its arguments or environment: `python3 -m unittest tests/fanout/test_prodguard.py`.

Each guarded script runs with production's names, a fake account and token, and curl, npx and wrangler on PATH as
stubs that record any call, so a guard that is missing or placed after the first call fails here, not on the account.
Each must exit 3, name the refusal, and record no call. Test names pass the guard (`Names`)."""
import os
import stat
import subprocess
import sys
import tempfile
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import prodguard  # noqa: E402

# (argv, extra environment): each tears down, sweeps or deploys under the names it is given.
PROD = [
    (["bash", "tests/m7/wp7/teardown.sh", "graft-prod", "/dev/null", "http://127.0.0.1:9"], {}),
    (["bash", "tests/m7/wp7/teardown.sh", "graft-", "/dev/null", "http://127.0.0.1:9"], {}),
    (["bash", "tests/m7/wp7/teardown.sh", "vault", "graft-prod-vault", "graft-prod-vault"], {}),
    (["bash", "tests/m8/lr8/teardown.sh", "graft-prod", "git-x.graftyard.dev"], {}),
    (["bash", "tests/m8/lr8/teardown.sh", "graft-m8x", "git.graftyard.dev"], {}),
    (["bash", "tests/m8/lr8/teardown.sh", "graft-m8x", "git-x.graftyard.dev"], {"EXTRA_SECRETS": "PAGER_DEST"}),
    (["bash", "tests/m8/lr8/watchdog.sh"], {"PREFIX": "graft-prod", "DRY": "1"}),
    (["python3", "tests/fanout/teardown.py", "--sweep", "--shardkill"], {"INSTALL": "graft-prod"}),
    (["python3", "tests/fanout/teardown.py", "1", "2"], {"INSTALL": "graft-pro"}),
    (["bash", "tests/m7/wp4/run7.sh", "down"], {"P": "graft-prod"}),
    (["bash", "tests/m7/wp17/run.sh", "down"], {"P": "graft-prod"}),
    (["bash", "tests/m7/wp7/m7t.sh", "down"], {"P": "graft-prod"}),
    (["bash", "tests/m7/wp7/m7b.sh", "down"], {"P": "graft-prod"}),
    (["bash", "tests/m7/wp7/m7p.sh", "down"], {"P": "graft-prod"}),
    (["bash", "tests/m7/wp7/f309.sh", "down"], {"P": "graft-prod"}),
    (["bash", "tests/m7/wp7/f309.sh", "window"], {"P": "graft-m7x"}),
    (["bash", "tests/m7/wp7/f309b.sh", "down"], {"P": "graft-prod"}),
    (["bash", "tests/m7/hosted/bf64.sh", "teardown"], {"BF64_INSTALL": "graft-prod"}),
    (["bash", "tests/oraclebed/lr4.sh", "down"], {"P": "graft-prod"}),
]


class Names(unittest.TestCase):
    def test_production_names_are_refused(self):
        for n in ("graft-prod", "graft-prod-site-a", "graft-prod-vault", "graft-", "graft", "", "graft-pro",
                  "git.graftyard.dev", "ssh.graftyard.dev", "mcp.git.graftyard.dev", "PAGER_DEST", "SSH_HOST_KEY_A"):
            self.assertIsNotNone(prodguard.refused(n), n)

    def test_test_names_pass(self):
        # graft-m2b and the rest share the account's `graft-` start but not production's prefix, either way round.
        for n in ("graft-m2b", "graft-m3f", "graft-m8lr9", "graft-m7r-src", "graft-agents-m4a", "git-lr8.graftyard.dev",
                  "ssh-m7p.graftyard.dev", "graft-m8lr9-ACTIONS_OIDC_KEY_A", "graft-p2"):
            self.assertIsNone(prodguard.refused(n), n)

    def test_the_operators_override_names_production_exactly(self):
        env = dict(os.environ, GRAFTYARD_TEARDOWN_PRODUCTION="graft-prod")
        r = subprocess.run([sys.executable, "tests/fanout/prodguard.py", "graft-prod"], cwd=ROOT, env=env)
        self.assertEqual(r.returncode, 0)
        env["GRAFTYARD_TEARDOWN_PRODUCTION"] = "1"
        r = subprocess.run([sys.executable, "tests/fanout/prodguard.py", "graft-prod"], cwd=ROOT, env=env)
        self.assertEqual(r.returncode, 3)


class Scripts(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        d = self.tmp.name
        self.calls = os.path.join(d, "calls")
        bin_ = os.path.join(d, "bin")
        os.mkdir(bin_)
        for tool in ("curl", "npx", "wrangler", "node", "jq"):
            p = os.path.join(bin_, tool)
            with open(p, "w") as f:
                f.write(f'#!/bin/sh\necho "{tool} $*" >>"{self.calls}"\necho "{{}}"\n')
            os.chmod(p, stat.S_IRWXU)
        home = os.path.join(d, "home")
        os.mkdir(home)
        open(os.path.join(home, ".env"), "w").close()
        self.env = {"PATH": f"{bin_}:/usr/bin:/bin", "HOME": home, "CLOUDFLARE_ACCOUNT_ID": "acct",
                    "CLOUDFLARE_API_TOKEN": "tok", "CLOUDFLARE_VAULT_ACCOUNT_ID": "vacct",
                    "CLOUDFLARE_VAULT_API_TOKEN": "vtok", "CF_WORKERS_SUBDOMAIN": "sub", "CF_ZONE_ID": "zone",
                    "GRAFT_EDGE": "http://127.0.0.1:9", "BED_TOKEN_FILE": "/dev/null",
                    "CLOUDFLARE_API_BASE": "http://127.0.0.1:9", "L": os.path.join(d, "l"), "K": os.path.join(d, "k"),
                    "RAW": os.path.relpath(os.path.join(d, "raw"), ROOT)}

    def tearDown(self):
        self.tmp.cleanup()

    def run_script(self, argv, extra):
        if os.path.exists(self.calls):
            os.remove(self.calls)
        return subprocess.run(argv, cwd=ROOT, env={**self.env, **extra}, capture_output=True, text=True, timeout=60)

    def test_every_guarded_script_stops_on_production_with_no_call(self):
        for argv, extra in PROD:
            with self.subTest(argv=" ".join(argv[1:]), env=extra):
                r = self.run_script(argv, extra)
                self.assertEqual(r.returncode, 3, r.stdout[-400:] + r.stderr[-400:])
                self.assertIn("prodguard: refused", r.stderr)
                self.assertFalse(os.path.exists(self.calls), open(self.calls).read() if os.path.exists(self.calls) else "")


if __name__ == "__main__":
    unittest.main()
