#!/bin/bash
# Rebuilds ~/.graft-m3f from graft-m3f's live bindings and rotates its secrets, as the 2026-12-11 F355 day did
# (tests/am1/results/install-m3f.md, that day's row), on the lead's approval of 2026-12-18 for M8-WP2 step 3. Nothing
# signs: no customer, release or keys2 material exists, so the state has no `customer.key`, `release.key`, `keys2/`,
# `m3/app.pem` or `genesis.signed`, and a step that signs cannot run from it.
#
#   bash tests/m8/wp2/m3fstate.sh read|tools|bed|pats|ssh|pack    -> tests/m8/raw/m3fstate/<step>.log
#
#   read   sites.json (the edge's GRAFTYARD_SITES), install.toml (`install` and `customer_key` only),
#          ssh/hostkeys.json (the edge's SSH_HOST_KEYS, the public slots, verbatim), site-vars.json (site a's
#          SHARD_INSTANCE), genesis-records.json (the tools edge's GENESIS), m3/m3.json (the seed's ids); and the SSH
#          fingerprints before (`meta/ssh` slot A and `ssh-keyscan ssh.graftyard.dev`)
#   tools  a new `TOKEN` on graft-m3f-tools-edge alone, first (`wrangler versions secret put` then a deploy of it),
#          written to tools.token; checked with `/whoami`
#   bed    a new `BED_TOKEN` on graft-m3f-edge, the same way, written to bed.token; checked on a `/_bed` route
#   pats   new member and admin PATs (tests/m3/hosted/setup.ts --pats, through the tools edge and the bed route), written
#          to m3/m3-tokens.txt; each checked with `GET /user`; the old PATs stay listed on their accounts
#   ssh    the fingerprints after, against `read`'s: the same three in slot A and from ssh-keyscan
#   pack   .amp/xfer/graft-m3f.tgz and its .sha256 (git-ignored), never printed
#
# The Secrets Store (the SSH host keys, the mint wrap key) and the Spectrum app for ssh.graftyard.dev are not touched:
# a secret version on the edge keeps every binding as it is. Token values go only to files (mode 0600) and wrangler's
# stdin, never to argv or a log. Needs CLOUDFLARE_*, CF_WORKERS_SUBDOMAIN and tests/m0's wrangler.
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
O=$REPO/tests/m8/raw/m3fstate; mkdir -p "$O"
M=$HOME/.graft-m3f
umask 077; mkdir -p "$M/ssh" "$M/m3"; chmod 700 "$M" "$M/ssh" "$M/m3"
EDGE=graft-m3f-edge TOOLS=graft-m3f-tools-edge
EH=https://$EDGE.$CF_WORKERS_SUBDOMAIN.workers.dev TH=https://$TOOLS.$CF_WORKERS_SUBDOMAIN.workers.dev
source "$REPO/tests/fanout/live.sh"
WR="$REPO/tests/m0/node_modules/.bin/wrangler"
scrub() { sed -E -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s#$HOME/#~/#g"; }
L=$O/$STEP.log
log() { { date -u +%FT%TZ; git rev-parse --short HEAD; cat; } | scrub >"$L"; cat "$L"; }
plain() { live_settings "$1" 2>/dev/null | jq -r --arg n "$2" '.result.bindings[] | select(.name == $n) | .text'; }
fingerprints() {
  echo "meta/ssh $(curl -s -m 30 "$EH/api/graftyard/v1/meta/ssh" | jq -c '{active, A: [.slots.A[]?.fingerprint]}')"
  echo "ssh-keyscan $(ssh-keyscan -T 15 ssh.graftyard.dev 2>/dev/null | ssh-keygen -lf - 2>/dev/null | awk '{print $2}' | sort | tr '\n' ' ')"
}
# A new 32-byte hex secret in $1 (0600), then a new version of script $2 with it as secret $3, deployed at 100%.
# `wrangler versions secret put` makes a version from the deployed one with only that secret changed.
rotate() {
  local file=$1 script=$2 name=$3 tmp
  tmp=$(mktemp "$M/.new.XXXXXX"); openssl rand -hex 32 >"$tmp"
  local before; before=$(live_version "$script")
  echo "before $script ${before:0:8}"
  "$WR" versions secret put "$name" --name "$script" --message "M8-WP2 m3f state rebuild: $name rotated" <"$tmp" >"$O/$STEP.raw" 2>&1
  local rc=$?; echo "secret put exit $rc"
  local v; v=$(grep -oE '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}' "$O/$STEP.raw" | grep -v "^$before\$" | tail -1)
  # The new token stays in $tmp (0600) on a failure, so a version uploaded but not deployed can still be deployed by hand.
  [ "$rc" = 0 ] && [ -n "$v" ] || { echo "no new version: stop ($(grep -iE 'error|✘' "$O/$STEP.raw" | head -2))"; rm -f "$O/$STEP.raw"; return 1; }
  "$WR" versions deploy "$v@100%" --name "$script" --message "M8-WP2 m3f state rebuild: $name rotated" -y >"$O/$STEP.raw" 2>&1
  echo "deploy ${v:0:8} exit $?"; rm -f "$O/$STEP.raw"
  echo "after $script $(live_version "$script" | cut -c1-8)"
  mv "$tmp" "$file"; chmod 600 "$file"
  # The tools edge's first check ran before the new version reached the edge and answered 401; 30 s later, 200.
  sleep 30
}

case $STEP in
read)
  { live_guard $EDGE $TOOLS graft-m3f-site-a graft-m3f-site-b graft-m3f-site-c
    plain $EDGE GRAFTYARD_SITES | jq . >"$M/sites.json"
    printf 'install = "%s"\ncustomer_key = "%s"\n' "$(plain $EDGE GRAFTYARD_INSTALL)" "$(plain $EDGE GRAFTYARD_CUSTOMER_KEY)" >"$M/install.toml"
    plain $EDGE SSH_HOST_KEYS >"$M/ssh/hostkeys.json"
    jq -n --arg s "$(plain graft-m3f-site-a SHARD_INSTANCE)" '{SHARD_INSTANCE: $s}' >"$M/site-vars.json"
    plain $TOOLS GENESIS | jq . >"$M/genesis-records.json"
    jq -n '{org: 7100001, member: 7100002, admin: 7100003, repo: 65536, app: 131072, installation: 7190001,
      client: "Iv1.0000000000020000"}' >"$M/m3/m3.json"
    echo "sites: $(jq -c '[.[] | {id, script, region}]' "$M/sites.json")"
    echo "install: $(grep -c '=' "$M/install.toml") keys; install $(grep -oE '"[0-9A-Z]{26}"' "$M/install.toml")"
    echo "hostkeys: active $(jq -r .active "$M/ssh/hostkeys.json"), slot A $(jq '.slots.A | length' "$M/ssh/hostkeys.json") keys"
    echo "site vars: $(cat "$M/site-vars.json" | jq -c .)"
    echo "genesis records: $(jq -c '.placements | keys' "$M/genesis-records.json")"
    fingerprints | tee "$O/ssh-before.txt"
    ls -la "$M" "$M/ssh" "$M/m3" | awk '{print $1, $NF}'
  } 2>&1 | log ;;
tools)
  { rotate "$M/tools.token" $TOOLS TOKEN || exit 1
    echo "whoami with the new token: $(curl -s -m 30 -o /dev/null -w '%{http_code}' -H @- "$TH/whoami" < <(printf 'authorization: Bearer %s\n' "$(cat "$M/tools.token")"))"
    echo "whoami with no token: $(curl -s -m 30 -o /dev/null -w '%{http_code}' "$TH/whoami")"
  } 2>&1 | log ;;
bed)
  { rotate "$M/bed.token" $EDGE BED_TOKEN || exit 1
    # `/_bed/fault?off=1` clears any armed site fault, as every sweep does first; it answers on any repository.
    echo "/_bed/fault?off=1 with the new token: $(curl -s -m 30 -o /dev/null -w '%{http_code}' -X POST -H @- "$EH/_bed/fault?off=1" < <(printf 'x-bed-token: %s\n' "$(cat "$M/bed.token")"))"
    echo "/_bed/fault?off=1 with no token: $(curl -s -m 30 -o /dev/null -w '%{http_code}' -X POST "$EH/_bed/fault?off=1")"
    echo "GET /api/v3/meta: $(curl -s -m 30 -o /dev/null -w '%{http_code}' "$EH/api/v3/meta")"
  } 2>&1 | log ;;
pats)
  { ln -sfn "$M/tools.token" tests/m0/.m0-token
    GRAFT_TOOLS_EDGE=$TH GRAFT_EDGE=$EH BED_TOKEN_FILE=$M/bed.token node tests/m3/hosted/setup.ts --out "$M/m3" --pats
    echo "setup.ts --pats exit $?"; rm -f tests/m0/.m0-token
    while read -r who tok; do
      echo "$who GET /user: $(curl -s -m 30 -H @- "$EH/api/v3/user" < <(printf 'authorization: token %s\n' "$tok") | jq -c '{login, id}')"
    done <"$M/m3/m3-tokens.txt"
    echo "a bad PAT: $(curl -s -m 30 -o /dev/null -w '%{http_code}' -H 'authorization: token ghp_000000000000000000000000000000000000' "$EH/api/v3/user")"
  } 2>&1 | log ;;
ssh)
  { fingerprints | tee "$O/ssh-after.txt"
    a=$(cut -d' ' -f2- "$O/ssh-before.txt"); b=$(cut -d' ' -f2- "$O/ssh-after.txt")
    [ "$a" = "$b" ] && echo "fingerprints: the same before and after" || { echo "FINGERPRINTS CHANGED"; exit 1; }
    grep -q 'A":\["SHA256' "$O/ssh-after.txt" || { echo "no slot A fingerprints"; exit 1; }
    for f in $(sed -n 's/^meta\/ssh .*"A":\[\(.*\)\]}/\1/p' "$O/ssh-after.txt" | tr -d '"' | tr ',' ' '); do
      grep -q "$f" <(grep '^ssh-keyscan' "$O/ssh-after.txt") && echo "slot A $f served by ssh.graftyard.dev" || { echo "slot A $f NOT served"; exit 1; }
    done
  } 2>&1 | log ;;
pack)
  { mkdir -p .amp/xfer
    tar -C "$HOME" -czpf .amp/xfer/graft-m3f.tgz .graft-m3f
    (cd .amp/xfer && sha256sum graft-m3f.tgz >graft-m3f.tgz.sha256)
    echo "files: $(tar -tzf .amp/xfer/graft-m3f.tgz | grep -v '/$' | sed 's#^.graft-m3f/##' | sort | tr '\n' ' ')"
    echo "sha256 $(cut -c1-16 .amp/xfer/graft-m3f.tgz.sha256)..., $(stat -c %s .amp/xfer/graft-m3f.tgz) bytes"
  } 2>&1 | log ;;
*) echo "step: read tools bed pats ssh pack"; exit 2 ;;
esac
