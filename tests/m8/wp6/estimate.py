#!/usr/bin/env python3
"""M8-WP6 Part 2's estimate from Part 1's measured rates (`tests/m8/results/m8-wp6-plan.md`, "Part 2's estimate is
then recomputed from those rates before it runs"). Each line is a measured Part 1 rate scaled to Part 2's quantity:

    python3 tests/m8/wp6/estimate.py RATES.json

RATES.json holds Part 1's measured figures:
  setup_usd            the prefix's spend from the chain's start to the load's (install, site day, seed, users)
  users                the users Part 1 joined, so setup scales per user
  load_h               the load's hours at its rate
  load_rate            requests a second Part 1 offered
  member_usd_h         Durable Object Member duration, rows and requests an hour during the load (all sites)
  member_duration_usd_h  the duration part of member_usd_h, which DURATION_CUT divides (K16's fix, `tick-while-due`)
  registry_usd_h       Registry objects an hour during the load
  client_usd_h         the load client's own Workers and Durable Objects an hour
  other_usd_h          the rest an hour during the load (edge Workers, hook sink, sequencers)
  shard_usd_h          git cache containers an hour during the load, per network used
  drain_usd            the spend from the load's end to the read-back

and Part 2's plan: N networks, its rate, the window, the shard instance's price ratio, and the seed's container
hours. Each can be set from the environment (NETS, RATE, USERS, WINDOW_H, SEED_H), with DURATION_CUT, how many times
less member duration a request bills than in Part 1 (default 1, Part 1's build). Prints each line and the total as
JSON."""
import json
import sys

r = json.load(open(sys.argv[1]))
P2 = dict(users=2000, rate=180, window_h=6, nets=100, seed_h=2.0, shard_ratio=0.1131 / 0.0742)
for k in ("window_h", "nets", "rate", "users", "seed_h"):
    P2[k] = float(__import__("os").environ.get(k.upper(), P2[k]))
# K16's fix cuts only the duration part of the member line (`tests/m8/results/m8-wp6-k16.md`).
cut = float(__import__("os").environ.get("DURATION_CUT", 1))
r["member_usd_h"] -= r.get("member_duration_usd_h", 0) * (1 - 1 / cut)
# Member duration follows the member objects in use, not the request rate: each request keeps a member active about
# 3 s (the host's tick runs ACTIVE_FOR_MS after any input, and a follower's raft call is held about 3.1 s), so a
# member at one request every 11 s bills a third of its wall time [measured in Part 1, per object; mechanism
# inference]. Part 2 sends about the same requests per user, so the members in use scale with users; the high end
# adds the 99 new networks' repository chains at Part 1's busiest members' rate, as linear in rate.
scale = P2["rate"] / r["load_rate"]
lines = {}
lines["setup (install, site day, users)"] = (r["setup_usd"] * P2["users"] / r["users"],) * 2
lines["seed (linux 5 GB, 98 small networks; containers while seeding)"] = (P2["seed_h"] * 3 * r["shard_usd_h"] * P2["shard_ratio"],
                                                                        P2["seed_h"] * 3 * r["shard_usd_h"] * P2["shard_ratio"] * 2)
lines["members during the window"] = (r["member_usd_h"] * P2["users"] / r["users"] * P2["window_h"],
                                      r["member_usd_h"] * scale * P2["window_h"])
lines["registries during the window"] = (r["registry_usd_h"] * scale * P2["window_h"],) * 2
lines["load client"] = (r["client_usd_h"] * scale * P2["window_h"],) * 2
lines["edge and other Workers"] = (r["other_usd_h"] * scale * P2["window_h"],) * 2
# Every used network warm on its home site for the window and the seed, at Part 2's instance size; a second copy on
# another site only where a client request reached it [design: `Serve::Skip`], read as 1 to 2 copies.
shard_h = (P2["window_h"] + P2["seed_h"]) * P2["nets"] * r["shard_usd_h"] * P2["shard_ratio"]
lines["git cache containers (N networks warm)"] = (shard_h, shard_h * 2)
lines["drain and teardown"] = (r["drain_usd"],) * 2
lo, hi = (round(sum(v[i] for v in lines.values()), 2) for i in (0, 1))
print(json.dumps({"lines": {k: [round(v[0], 2), round(v[1], 2)] for k, v in lines.items()}, "low": lo, "high": hi}, indent=1))
