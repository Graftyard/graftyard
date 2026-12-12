#!/usr/bin/env python3
"""F349's step 2 line (the lead's ruling of 2026-12-12): every `graft-ops gate Front` probe read between FROM and TO,
one per log line, unfolded (`logs.py` folds digits, so a 200 read and a 403 read land in one line). Prints each read
as JSON (time, statuses, the front versions that answered) and a summary line; exits 1 unless there is at least one
read and every probe of every read answered 200 from the version starting with N1. Needs CLOUDFLARE_ACCOUNT_ID and
CLOUDFLARE_API_TOKEN (sent as a header only).

  probereads.py PREFIX FROM_ISO TO_ISO N1
"""
import json, os, re, sys

sys.path.insert(0, os.path.dirname(__file__))
import logs  # noqa: E402

prefix, a, b, n1 = sys.argv[1], logs.ms(sys.argv[2]), logs.ms(sys.argv[3]), sys.argv[4]
seen, reads = set(), []
t = a
while t < b:
    for e in logs.query(prefix, "graft-ops gate Front: probes of N+1", t, min(b, t + logs.WINDOW)):
        msg = ((e.get("$metadata") or {}).get("message") or "").strip()
        if (e["timestamp"], msg) in seen or "probes of N+1" not in msg:
            continue
        seen.add((e["timestamp"], msg))
        answers = re.findall(r'Some\(\((\d+), (?:Some\("([0-9a-f-]+)"\)|None)', msg) + [("threw", "")] * msg.count("None, ")
        reads.append({"at": logs.iso(e["timestamp"]), "statuses": [int(s) if s.isdigit() else s for s, _ in answers],
                      "front": sorted({v[:8] for _, v in answers if v}), "verdict": msg.rsplit("-> ", 1)[-1][:120]})
    t += logs.WINDOW
reads.sort(key=lambda r: r["at"])
for r in reads:
    print(json.dumps(r))
ok = [r for r in reads if r["statuses"] and all(s == 200 for s in r["statuses"]) and r["front"] == [n1[:8]]]
print(json.dumps({"reads": len(reads), "all_200_from_n1": len(ok), "first": reads[0]["at"] if reads else None,
                  "last": reads[-1]["at"] if reads else None}))
sys.exit(0 if reads and len(ok) == len(reads) else 1)
