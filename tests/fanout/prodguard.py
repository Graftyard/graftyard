#!/usr/bin/env python3
"""The production install's guard for test teardowns and sweeps (`FRAME.md`, "Operator decision, 2026-12-19, the
production install shares the test account"; `tests/m8/results/m8-wp9-plan.md`). Production runs in the test account
under PREFIX, and a teardown deletes every resource whose name starts with the prefix it is given, so a prefix that
covers PREFIX's names (`graft-`, `graft-prod`, an empty one) deletes production. Production's hostnames and the
secrets it binds by a fixed name, which no prefix covers, are refused too. Every teardown and sweep that takes its
prefix, host or secret names from its arguments or environment calls this before anything else:

    python3 tests/fanout/prodguard.py NAME...    exit 3 naming each refusal, nothing done; else exit 0

`tests/fanout/test_prodguard.py` runs each guarded script with production's names and checks that it stops with no
API call. GRAFTYARD_TEARDOWN_PRODUCTION=graft-prod lets every name through: the operator's teardown of a failed
production install before it serves anyone, never a test row's."""
import os
import sys

PREFIX = "graft-prod"
HOSTS = ("git.graftyard.dev", "mcp.git.graftyard.dev", "ssh.graftyard.dev")
# Fixed names in the account's one Secrets Store that production binds: `graftyard alerts init`'s destination, and
# graft-m3f's SSH host-key slots, which production serves after the cutover (R60).
SECRETS = ("PAGER_DEST", "SSH_HOST_KEY_A", "SSH_HOST_KEY_B")


def refused(name):
    """Why `name` may not be torn down, or None."""
    if os.environ.get("GRAFTYARD_TEARDOWN_PRODUCTION") == PREFIX:
        return None
    if name.startswith(PREFIX) or PREFIX.startswith(name):
        return f"{name!r} covers the production prefix {PREFIX}"
    if name in HOSTS:
        return f"{name} is a production hostname"
    if name in SECRETS:
        return f"{name} is a secret production binds"
    return None


def guard(*names):
    why = [w for w in map(refused, names) if w]
    if why:
        print("prodguard: refused, nothing done: " + "; ".join(why), file=sys.stderr, flush=True)
        sys.exit(3)


if __name__ == "__main__":
    guard(*sys.argv[1:])
