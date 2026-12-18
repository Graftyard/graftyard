#!/usr/bin/env bash
# opsbed: M8-WP12's operator tools against a local install, at $0 (`build/BUILD-PLAN.md`, M8-WP12, LR-12). migbed's
# bed (three site scripts of the site's own build and the edge's own build, in local workerd) with a trust anchor on
# the edge and no `GRAFTYARD_GENESIS`, so the edge reads the `Release` group as a product edge does. Then only the
# operator's own commands, as `docs/admin-guide.md` gives them: `graftyard init`, `genesis`, `sign`, `install`,
# `placement set default`, `admin name-install`, `admin account` (twice: the claim, then the account with
# --site-admin and a PAT), `admin bootstrap`, `mint-key rotate`, each sent with `import send`; the sign-in link's
# page and its form post; `vault token` and `release entries`; `release build`; and `runners register`. Every check
# reads the product's own routes. The bed's builds are test-faults builds, but nothing here calls a test route.
#   bash tests/opsbed/run.sh                 # build site, edge and the CLI, serve, run, stop
#   B=<dir> bash tests/opsbed/run.sh         # reuse builds in <dir>/{site,edge}; KEEP=1 leaves the bed up
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
(cd "$root" && CARGO_INCREMENTAL=0 cargo build -q -p graftyard) || exit 1
B=${B:-$(mktemp -d)}; export B
K=$B/ops; mkdir -p "$K"; chmod 700 "$K"
G() { "$root/target/debug/graftyard" --config "$K/install.toml" "$@"; }
key() { openssl genpkey -algorithm ed25519 -out "$1.key" 2>/dev/null && openssl pkey -in "$1.key" -pubout -out "$1.pub" 2>/dev/null; }
[ -s "$K/customer.key" ] || key "$K/customer"
[ -s "$K/release.key" ] || key "$K/release"
# install.toml for migbed's three sites (tests/m3/finish/sites4.json's first three, as `mb-site-<id>`).
if [ ! -s "$K/install.toml" ]; then
  G init --account opsbed --zone mb.example --customer-key "$K/customer.pub" >/dev/null || exit 1
  python3 - "$K/install.toml" "$root" <<'PY' || exit 1
import json, sys
p, root = sys.argv[1], sys.argv[2]
t = "".join(l + "\n" for l in open(p).read().splitlines() if l not in ("sites = []", "rtt = []"))
for s in json.load(open(f"{root}/tests/m3/finish/sites4.json"))[:3]:
    t += f'\n[[sites]]\nid = {s["id"]}\nscript = "mb-site-{s["id"]}"\naccount = "opsbed"\nregion = "{s["region"]}"\n'
    t += f'bucket = "mb-packs-{s["id"]}"\nspare = false\n\n[sites.link.binding]\nmember_class = "Member"\n'
for a, b, ms in [(0, 1, 90), (0, 2, 180), (1, 2, 170)]:
    t += f"\n[[rtt]]\nfrom = {a}\npeer = {b}\nmedian_ms = {ms}\nat = 1\n"
open(p, "w").write(t)
PY
fi
ANCHOR=$(python3 -c 'import re,sys; t=open(sys.argv[1]).read(); print(re.search(r"^install\s*=\s*\"([^\"]*)\"", t, re.M).group(1), re.search(r"^customer_key\s*=\s*\"([^\"]*)\"", t, re.M).group(1))' "$K/install.toml")
read -r INSTALL CUSTOMER <<<"$ANCHOR"
export FORMATS="$(cat "$root/tests/importbed/formats.txt")"
# The trust anchor on every script, as `sites add` and the deploy tools set it.
export SITE_VARS="{\"GRAFTYARD_ACTIVITY\": \"1\", \"GRAFTYARD_INSTALL\": \"$INSTALL\", \"GRAFTYARD_CUSTOMER_KEY\": \"$CUSTOMER\"}"
export EDGE_VARS="{\"GRAFTYARD_INSTALL\": \"$INSTALL\", \"GRAFTYARD_CUSTOMER_KEY\": \"$CUSTOMER\"}"
export NO_GENESIS=1
# The sites' run-service key, which runner registration's shard call needs (migbed's RUN_KEY).
export RUN_KEY=1
export DRIVER="d() { bash $here/drive.sh \"\$1\" \"$K\"; }; d"
exec bash "$root/tests/migbed/run.sh"
