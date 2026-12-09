#!/bin/bash
# BF-87's watch loop: one `watch` and one `fold` sample of tests/m7/wp15/bf87.mjs every minute into
# tests/m7/raw/bf87/watch.jsonl and fold.jsonl, the spend line every fifth, until 16:15Z or a stop.
#
#   GRAFT_EDGE=https://graft-m2b-edge.<sub>.workers.dev bash tests/m7/wp15/bf87watch.sh
set -uo pipefail
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
O=tests/m7/raw/${RUN:-bf87}; mkdir -p "$O"
scrub() { sed -E -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s#$HOME/#~/#g"; }
n=0
while [ "$(date -u +%H:%M)" \< "${HARD:-16:15}" ]; do
  node tests/m7/wp15/bf87.mjs watch 2>&1 | scrub >>"$O/watch.jsonl"
  node tests/m7/wp15/bf87.mjs fold 2>&1 | scrub >>"$O/fold.jsonl"
  if [ $((n % 5)) = 0 ]; then
    s=$(bash tests/m7/wp15/bf87row.sh spend 2>&1 | tail -3)
    echo "$(date -u +%FT%TZ) $s" | tr '\n' ' ' >>"$O/spend.txt"; echo >>"$O/spend.txt"
    grep -q "^STOP" <<<"$s" && { echo "STOP $(date -u +%T)" >>"$O/spend.txt"; exit 3; }
  fi
  n=$((n + 1)); sleep 60
done
