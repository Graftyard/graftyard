#!/usr/bin/env python3
"""LR-6's bill line (`tests/m8/results/m8-wp6-plan.md`, "The bill"): `scripts/cost.py`'s formulas applied to a run's
own measured quantities, beside the account's read of the same window by product, as acctcost.py prices it.

    python3 tests/m8/wp6/costlines.py TIER REQUESTS NET_HOURS INSTANCE MEASURED.json

TIER is cost.py's tier whose workload mix the run sent (`medium` for Part 1, `large` for Part 2). REQUESTS is the
requests the run sent; NET_HOURS the git cache container hours it measured, at INSTANCE (`standard-3` or
`standard-4`). cost.py's request-driven lines are taken per request of its own month, with no allowance, as the
account read counts none, and scaled to REQUESTS; its container memory and disk lines are priced per NET_HOURS.
MEASURED.json is acctcost.py's first line for the run's window (`workers`, `do_requests`, `do_duration`, `do_rows`,
`containers`). Prints each product's model and measured dollars and their ratio as JSON."""
import json
import os
import sys

sys.argv, args = sys.argv[:1], sys.argv[1:]
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "../../../scripts"))
import cost  # noqa: E402

tier, reqs, net_h, inst, measured = args[0], float(args[1]), float(args[2]), args[3], json.load(open(args[4]))
for k in cost.INCLUDED:
    cost.INCLUDED[k] = 0
lines = cost.model(tier)
_, w = cost.workload(tier)
month = w["api"] + w["meta"] + w["pushes"] + w["jobs"] + w["fetches"]
per = lambda name: lines.get(name, 0.0) / month * reqs
model = {
    "workers": per("Workers requests") + per("Workers CPU (graft-front, edge, sites)"),
    "do_requests": per("Durable Objects requests"),
    "do_duration": per("Durable Objects duration"),
    "do_rows": per("Durable Objects SQLite rows written") + per("Inbox Durable Objects (notifications, feeds, cross-repository lists)")
    + per("Fold audit refolds (repository chains that moved since their last match)"),
}
_, vcpu, gib, gb = next(v for v in cost.INSTANCE.values() if v[0] == inst)
model["containers"] = net_h * 3600 * (gib * cost.price("cf.containers.memory") + gb * cost.price("cf.containers.disk")) \
    + per("Containers vCPU (active)")
out = {k: {"model": round(model[k], 2), "measured": measured.get(k, 0.0),
           "ratio": round(measured.get(k, 0.0) / model[k], 1) if model[k] else None} for k in model}
tm, tr = sum(model.values()), sum(measured.get(k, 0.0) for k in model)
print(json.dumps({"tier": tier, "requests": reqs, "netHours": net_h, "lines": out,
                  "total": {"model": round(tm, 2), "measured": round(tr, 2), "ratio": round(tr / tm, 2) if tm else None}}, indent=1))
