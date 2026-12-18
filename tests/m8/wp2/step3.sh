#!/bin/bash
# M8-WP2 step 3 on graft-m3f (tests/m8/results/m8-wp2-hosted-plan.md, "Step 3"; the lead's GO of 2026-12-18, stop $2):
# one site day from this tree, then the row (tests/m8/wp2/step3.mjs). State from the rebuild (tests/m8/wp2/m3fstate.sh).
# One step per call, each logged to tests/m8/raw/step3/<step>.log, scrubbed.
#
#   bash tests/m8/wp2/step3.sh state|image|site|edge|crons|smoke|sweep|spend
#
#   state  versions, vars and crons of the edge, tools edge and sites; running containers; the day's start meter;
#          F173's idle DO rows for the hour before (do_hours.py)
#   image  a gitshard image from this tree's containers/git, pushed digest-pinned (b024a-day.sh's method), to
#          ~/.graft-step3/img; the sshfront image stays F355's (containers/ssh unchanged since, checked here)
#   site   this tree's test-faults site build (build it first) with that image, `--vars` standard-4, `--ssh`,
#          `--edge graft-m3f-edge`, `--export-bucket graft-m3f-export`; every site day keeps SSH on (install-m3f.md)
#   edge   this tree's test-faults edge with `--ssh`, `--export-bucket`, `--ops graft-m3f-ops` and the live FORMATS_ENABLED
#          unchanged; then the tools edge from this tree
#   crons  every site's schedules `[]`, as each m3f day leaves them (b024a-day.sh)
#   smoke  meta 200, meta/ssh slot A, ssh-keyscan's fingerprints against the rebuild's, SSH_KILL on each site
#   sweep  every git shard torn down (teardown.py --sweep), then the spend
# No signed Release entry: m3f's release keys are lost.
set -uo pipefail
STEP=${1:?step}
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
O=$REPO/tests/m8/raw/step3; mkdir -p "$O"
W=$HOME/.graft-step3; mkdir -p "$W"; chmod 700 "$W"
M=$HOME/.graft-m3f
source tests/am1/lf13/env-m3f.sh
EDGE=graft-m3f-edge TOOLS=graft-m3f-tools-edge SITES="graft-m3f-site-a graft-m3f-site-b graft-m3f-site-c"
STOP=${STOP:-2}
A=$CLOUDFLARE_ACCOUNT_ID
B="https://api.cloudflare.com/client/v4/accounts/$A"
api() { curl -s -m 120 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$B$1" "${@:2}"; }
source "$REPO/tests/fanout/live.sh"
STORE=${CF_SECRETS_STORE_ID:-$(api /secrets_store/stores | jq -r '.result[0].id')}
scrub() { sed -E -e "s/$A/<install-account>/g" -e "s/$STORE/<store>/g" -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s#$HOME/#~/#g" -e "s#$REPO/#<checkout>/#g"; }
N=$(ls "$O" | grep -c "^$STEP" || true)
L="$O/$STEP$( [ "$N" -gt 0 ] && echo "-$((N + 1))" ).log"
log() { { date -u +%FT%TZ; git rev-parse --short HEAD; cat; } | scrub >"$L"; cat "$L"; }
deployment() { api "/workers/scripts/$1/deployments" | jq -c --arg n "$1" '.result.deployments[0] | {script: $n, created_on, versions: [.versions[]? | "\(.version_id[0:8]) \(.percentage)"]}'; }
plain() { live_settings "$1" 2>/dev/null | jq -c '[.result.bindings[] | select(.type == "plain_text") | {(.name): .text}] | add'; }
crons() { api "/workers/scripts/$1/schedules" | jq -c '[.result.schedules[]?.cron]'; }
cost() { PREFIX=graft-m3f python3 tests/fanout/acctcost.py "$(date -u +%Y-%m-%dT00:00:00Z)" | head -1 | jq -r '.prefix_usd // 0'; }
spend() {
  local day; day=$(cost)
  if [ -s "$W/cost.start" ]; then
    local s; s=$(cat "$W/cost.start"); local row; row=$(python3 -c "print(round($day - $s, 3))")
    echo "graft-m3f today \$$day; the step \$$row since \$$s (stop \$$STOP)"
    python3 -c "import sys; sys.exit(0 if $row < $STOP else 1)" || echo "STOP: past \$$STOP"
  else echo "graft-m3f today \$$day"; fi
}
stopped() { spend | tee /dev/stderr | grep -q "^STOP" && { echo "not run: past a stop"; return 0; }; return 1; }
running() { for a in $(api "/containers/applications" | jq -r '.result[] | select(.name | test("^graft-m3f-site-.-gitshard$")) | .id'); do
  api "/containers/applications/$a/instances?per_page=1000" | jq -r '.result.instances[]? | select(.status.state == "running") | .name'; done | wc -l; }
# F355's sshfront image (tests/m6/raw/b024a/day-f355-images.log), which the sites run.
SIMG=registry.cloudflare.com/$A/graft-m3f-sshfront@sha256:582ef2ad163f5e099fa294da7ef874be752a99bbdea3496cde01344441f311b1
fingerprints() {
  echo "meta/ssh $(curl -s -m 30 "$GRAFT_EDGE/api/graftyard/v1/meta/ssh" | jq -c '{active, A: [.slots.A[]?.fingerprint]}')"
  echo "ssh-keyscan $(ssh-keyscan -T 15 ssh.graftyard.dev 2>/dev/null | ssh-keygen -lf - 2>/dev/null | awk '{print $2}' | sort | tr '\n' ' ')"
}

case $STEP in
spend) { spend; } 2>&1 | log ;;
state)
  { for s in $EDGE $TOOLS $SITES; do echo "$(deployment $s) crons $(crons $s)"; done
    for s in $SITES; do echo "  $s vars $(plain $s | jq -c 'del(.GRAFTYARD_SITES, .GRAFTYARD_INSTALL, .GRAFTYARD_CUSTOMER_KEY)')"; done
    echo "  edge FORMATS_ENABLED $(plain $EDGE | jq -r .FORMATS_ENABLED)"
    echo "shard containers running: $(running)"
    [ -s "$W/cost.start" ] || cost >"$W/cost.start"
    [ -s "$W/t.start" ] || date -u +%FT%TZ >"$W/t.start"
    for s in $EDGE $TOOLS $SITES; do [ -s "$W/$s.version" ] || live_version $s >"$W/$s.version"; done
    # F173: the install's idle DO rows, the hour before the day.
    h=$(date -u -d '-1 hour' +%Y-%m-%dT%H:00:00Z); e=$(date -u +%Y-%m-%dT%H:00:00Z)
    python3 tests/m8/raw/step1/do_hours.py graft-m3f "$h" "$e" | tee "$O/do-before.txt"
    spend
  } 2>&1 | log ;;
image)
  { ! stopped || exit 3
    echo "containers/ssh changed since 3c2ffcebf (F355's sshfront): $(git diff --quiet 3c2ffcebf HEAD -- containers/ssh ':!*_test.go' && echo no || echo YES)"
    git diff --quiet 3c2ffcebf HEAD -- containers/ssh ':!*_test.go' || { echo "containers/ssh changed: build an sshfront image too"; exit 1; }
    T=m8s3-$(git rev-parse --short HEAD)
    bin=$(mktemp -d); printf '#!/bin/sh\nexec sudo -n docker "$@"\n' >"$bin/docker"; chmod +x "$bin/docker"
    sudo -n docker build -q -t "graft-m3f-gitshard:$T" containers/git | tail -1
    G=$(cd tests/m0 && WRANGLER_DOCKER_BIN="$bin/docker" npx wrangler containers push "graft-m3f-gitshard:$T" 2>&1 | grep -oE 'sha256:[0-9a-f]{64}' | tail -1)
    rm -rf "$bin"
    [ -n "$G" ] || { echo "the image push gave no digest: stop"; exit 1; }
    echo "registry.cloudflare.com/$A/graft-m3f-gitshard@$G" >"$W/img"; echo "IMG=$(cat "$W/img")"
    spend
  } 2>&1 | log ;;
site)
  { live_guard $SITES
    ! stopped || exit 3
    [ -s workers/site/build/index.js ] || { echo "no site build: run worker-build --release --features test-faults in workers/site"; exit 1; }
    IMG=$(cat "$W/img" 2>/dev/null); [ -n "$IMG" ] || { echo "no image: run the image step"; exit 1; }
    echo "image: $(echo "$IMG" | sed 's/\(sha256:.\{12\}\).*/\1.../; s#registry.cloudflare.com/[^/]*/#registry/#')"
    for s in $SITES; do echo "before $(deployment $s)"; done
    node workers/site/deploy.mjs "$M/sites.json" --test-faults --anchor "$M/install.toml" --image "$IMG" --skip-build \
      --vars "$M/site-vars.json" --ssh "$STORE" --ssh-image "$SIMG" --edge $EDGE --export-bucket graft-m3f-export \
      >"$W/site.deploy.raw" 2>&1; rc=$?; echo "site exit $rc"
    grep -E "Current Version|rror" "$W/site.deploy.raw" | sed 's/\x1b\[[0-9;]*m//g' | tail -8
    for s in $SITES; do echo "after $(deployment $s) $(plain $s | jq -c 'del(.GRAFTYARD_SITES, .GRAFTYARD_INSTALL, .GRAFTYARD_CUSTOMER_KEY)')"; done
    sleep 10; echo "GET /api/v3/meta: $(curl -s -o /dev/null -w '%{http_code}' "$GRAFT_EDGE/api/v3/meta")"
    spend
  } 2>&1 | log ;;
edge)
  { live_guard $EDGE
    ! stopped || exit 3
    F=$(plain $EDGE | jq -r .FORMATS_ENABLED); echo "live FORMATS_ENABLED: $F"
    [ -n "$F" ] && [ "$F" != null ] || { echo "no live FORMATS_ENABLED: stop"; exit 1; }
    echo "before $(deployment $EDGE)"
    (unset CARGO_TARGET_DIR; CARGO_INCREMENTAL=0 node tests/m1/integ/deploy-edge.mjs "$M/sites.json" $EDGE --test-faults \
      --anchor "$M/install.toml" --ops graft-m3f-ops --ssh "$M/ssh/hostkeys.json" --var FORMATS_ENABLED="$F" \
      --export-bucket graft-m3f-export >"$W/edge.deploy.raw" 2>&1); echo "edge exit $?"
    grep -E "Current Version|rror" "$W/edge.deploy.raw" | sed 's/\x1b\[[0-9;]*m//g' | tail -4
    echo "after $(deployment $EDGE); FORMATS_ENABLED the same: $([ "$(plain $EDGE | jq -r .FORMATS_ENABLED)" = "$F" ] && echo yes || echo NO)"
    SITES=$M/sites.json GENESIS=$M/genesis-records.json EDGES=$TOOLS node tests/m1/wp7/deploy-edge.mjs >"$W/tools.deploy.raw" 2>&1
    echo "tools edge exit $?"; grep -E "Current Version|rror" "$W/tools.deploy.raw" | tail -2
    sleep 15
    echo "GET /api/v3/meta: $(curl -s -o /dev/null -w '%{http_code}' "$GRAFT_EDGE/api/v3/meta")"
    echo "tools whoami: $(curl -s -m 30 -o /dev/null -w '%{http_code}' -H @- "$GRAFT_TOOLS_EDGE/whoami" < <(printf 'authorization: Bearer %s\n' "$(cat "$M/tools.token")"))"
    echo "bed route: $(curl -s -m 30 -o /dev/null -w '%{http_code}' -X POST -H @- "$GRAFT_EDGE/_bed/fault?off=1" < <(printf 'x-bed-token: %s\n' "$(cat "$M/bed.token")"))"
    spend
  } 2>&1 | log ;;
crons)
  { for try in 1 2 3 4; do
      for s in $SITES; do
        api "/workers/scripts/$s/schedules" -X PUT -H 'content-type: application/json' -d '[{"cron":"0 0 1 1 *"}]' >/dev/null; sleep 3
        api "/workers/scripts/$s/schedules" -X PUT -H 'content-type: application/json' -d '[]' >/dev/null
      done
      left=0; for s in $SITES; do [ "$(crons $s)" = "[]" ] || left=1; done
      [ $left = 0 ] && break; sleep 10
    done
    for s in $EDGE $TOOLS $SITES; do echo "$s crons $(crons $s)"; done
  } 2>&1 | log ;;
smoke)
  { echo "GET /api/v3/meta: $(curl -s -o /dev/null -w '%{http_code}' "$GRAFT_EDGE/api/v3/meta")"
    fingerprints | tee "$W/ssh-now.txt"
    a=$(cut -d' ' -f2- tests/m8/raw/m3fstate/ssh-before.txt); b=$(cut -d' ' -f2- "$W/ssh-now.txt")
    [ "$a" = "$b" ] && echo "fingerprints: the same as the rebuild's" || echo "FINGERPRINTS CHANGED"
    for s in $SITES; do echo "$s SSH_KILL=$(plain $s | jq -r .SSH_KILL) EXPORT=$(plain $s | jq -r .GRAFTYARD_EXPORT)"; done
    TOK=$(cat "$M/tools.token")
    for site in 0 1 2; do
      echo "ssh_status $site $(curl -s -m 30 -H @- -H 'content-type: application/json' -d "{\"site\":$site}" "$GRAFT_TOOLS_EDGE/ssh_status" \
        < <(printf 'authorization: Bearer %s\n' "$TOK") | jq -c '{status, running: .v.running, banner: .v.banner}')"
    done
    unset TOK
  } 2>&1 | log ;;
sweep)
  { GRAFT_EDGE=$GRAFT_EDGE INSTALL=graft-m3f BED_TOKEN_FILE=$M/bed.token python3 tests/fanout/teardown.py --sweep
    rc=$?; echo "sweep exit $rc"
    left=$(running); echo "shard containers running: $left"
    spend
    [ "$rc" = 0 ] && [ "$left" = 0 ] || { echo "SWEEP FAILED: $left shard containers still running"; exit 2; }
  } 2>&1 | log ;;
*) echo "step: state site edge crons smoke sweep spend"; exit 2 ;;
esac
