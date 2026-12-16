#!/usr/bin/env bash
# Pages per leader commit as a repository member's SQLite grows under BF-62's load, one change per variant (`bed.py`).
# Seeds SEED comment rows once into $B/base.db (1,210,000 by default, about 3.6 GB and 8 minutes), then runs each
# variant from a copy of it for N entries (13,000, about graft-m7full16's leader term, 7 minutes each) and prints
# each one's first and last windows. Needs about 4 GB free in $B for each copy that runs at once. Fails if the DDL
# and statements bed.py copies are not in the member's code verbatim.
#   B=<dir on disk> bash tests/pagebed/run.sh              # all four variants
#   B=<dir> VARIANTS="base automerge0" N=3000 bash tests/pagebed/run.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
B=${B:?set B to a directory on disk}; N=${N:-13000}; export SEED=${SEED:-1210000} WINDOW=${WINDOW:-500}
# bed.py's copies, verbatim in the member's code.
python3 - "$here/bed.py" "$root" <<'PY'
import importlib.util, sys
spec = importlib.util.spec_from_file_location("bed", sys.argv[1]); bed = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bed); root = sys.argv[2]
src = {f: open(f"{root}/workers/site/src/{f}").read() for f in ("host.rs", "tier.rs", "txn.rs")}
want = [("host.rs", q) for q in bed.HOST_DDL] + [("host.rs", bed.REQUEST_CUT), ("txn.rs", bed.REQUEST_INSERT)]
want += [("tier.rs", q) for q in (bed.TIER_CREATE, bed.TIER_CREATE0, bed.NAMED_CREATE, bed.FTS_ISSUE, bed.FTS_COMMENT,
                                  bed.WRITE, bed.WRITE0, bed.FTS_DELETE, bed.FTS_INSERT2, bed.FTS_INSERT1)]
bad = [q for f, q in want if q not in src[f]]
if bad:
    sys.exit("bed.py differs from the member's code: " + "; ".join(bad))
PY
mkdir -p "$B"
[ -f "$B/base.db" ] || python3 "$here/bed.py" base "$B" | tail -n 1
for v in ${VARIANTS:-base automerge0 seqrid archive}; do
  python3 "$here/bed.py" run "$B" "$v" "$N" >"$B/$v.out"
  python3 - "$B/$v.out" "$v" <<'PY'
import json, sys
rs = [json.loads(l) for l in open(sys.argv[1]) if '"entry"' in l]
for r in (rs[0], rs[-1]):
    print(sys.argv[2], json.dumps({k: r[k] for k in ("entry", "frames", "framesMean", "bursts", "requests", "logBytes")}))
PY
done
