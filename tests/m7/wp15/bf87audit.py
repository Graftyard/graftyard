#!/usr/bin/env python3
"""BF-87's fold audit read: each site's `fold audit {...}` report since --since (Workers Logs), with the rows for the
row's chain in full: the leader's refold (snapshots plus archives, `crate::load`) and every voter's digests at its
index (`workers/site/src/fold_audit.rs`).

    python3 tests/m7/wp15/bf87audit.py --since 2026-12-08T13:34:00Z [--chain repo:65560]
"""
import argparse
import json
import os
import sys
from datetime import datetime

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "wp12"))
import sweeplog  # noqa: E402

a = argparse.ArgumentParser()
a.add_argument("--since", required=True)
a.add_argument("--chain", default="repo:65560")
o = a.parse_args()
since = int(datetime.fromisoformat(o.since.replace("Z", "+00:00")).timestamp() * 1000)
for site in "abc":
    for at, m in sweeplog.events(f"graft-m2b-site-{site}", since, "fold audit {"):
        t = str(m)
        v = json.loads(t[t.index("{"):])
        chains = v.get("chains", [])
        mine = [c for c in chains if c.get("chain") == o.chain]
        print(json.dumps({"site": site, "at": sweeplog.hm(at), "alarms": v.get("alarms"),
                          "chains": [c.get("chain") for c in chains], "row": mine}))
