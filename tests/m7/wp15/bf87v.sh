#!/bin/bash
# BF-87's vault-only rerun (tests/m7/results/bf87-vault-rerun-plan.md), on the lead's GO of 2026-12-09: the whole row in
# one process, meant to run as the orb service `bf87v`. Any end, failure or stop (`amp orb service stop`, INT, TERM)
# hands the teardown to a systemd unit of its own (tests/m7/wp15/teardown.sh), which tears the row down and reads it
# back past the service's 90-second kill; vault8's inline teardown was cut there. Stops: $STOP (default $2) on graft-m2b plus the vault account,
# against the row's start; HARD_MIN minutes from the start (default 150); the reaper's `running` above 2 for 5
# minutes. Ends early once every vault clause has its answer, or, with SNAP_REPOS (vault7), once the restore plan holds
# every row repository and none of them stuck.
#
#   bash tests/m7/wp15/bf87v.sh            -> tests/m7/raw/$RUN/{row.log, *.log, *.jsonl, restore-plan.json}
#
# RUN (default bf87v), VAULT (graft-m2b-vault2) and NAME (bf87b) name a later rerun's own row directory, vault and row
# repository. Needs the site build in workers/site/build, the test-faults vault build in ~/.graft-$RUN/vaultbuild,
# target/release/graftyard, and ROW_REPO (m2b/$NAME's id) in ~/.graft-$RUN/row.env; with none there, the row creates
# m2b/$NAME and writes it (row 9). Row 9 also stops on clause 1's fail or any `lost` pass, and ends only once the
# vault's feed is past the row chain's last GC run. TO_HARD=1 (vault11, a confirmation row judged on the try rule)
# skips every early end, so the row runs to its hard stop or its spend stop. BURST_REPOS (vault12) with BURST_MIN forces
# a snapshot of each of those repositories BURST_MIN minutes after the vault's start, a burst like vault11's at 08:31Z.
set -uo pipefail
REPO=$(cd "$(dirname "$0")/../../.." && pwd); cd "$REPO"
RUN=${RUN:-bf87v}
set -a; . "$HOME/.env"; set +a
export RUN VAULT=${VAULT:-graft-m2b-vault2} NAME=${NAME:-bf87b} STOP=${STOP:-2}
export GRAFT_EDGE=https://graft-m2b-edge.$CF_WORKERS_SUBDOMAIN.workers.dev
O=tests/m7/raw/$RUN; W=$HOME/.graft-$RUN; mkdir -p "$O" "$W"
. tests/m7/wp15/teardown.sh
. tests/m7/wp15/sampleguard.sh
# One row per GO: a supervisor that restarts this script must not start a second row once the first began its
# teardown. Under a service it idles, so `Restart=always` does not loop.
if [ -z "${ROW_TEARDOWN:-}" ] && { teardown_started || grep -q "teardown done" "$O/row.log" 2>/dev/null; }; then
  echo "$RUN: a teardown began in $W (teardown.lock) or $O/row.log; move both aside for a new row" >&2
  [ -n "${INVOCATION_ID:-}" ] && exec sleep infinity; exit 0
fi
# Row 9 (the lead's GO of 2026-12-10): a fresh row repository, created in the row when row.env names none.
CREATED=
if [ ! -s "$W/row.env" ]; then
  T=$(cut -d' ' -f1 "$HOME/.graft-m2b/tokens.txt" | head -1)
  h=(-H "authorization: token $T" -H "user-agent: graftyard-bf87/1")
  id=$(curl -s -m 60 "${h[@]}" "$GRAFT_EDGE/api/v3/repos/m2b/$NAME" | jq -r '.id // empty')
  [ -n "$id" ] && { echo "$RUN: m2b/$NAME exists ($id); name a new NAME or write $W/row.env" >&2; exit 1; }
  id=$(curl -s -m 60 "${h[@]}" -H "content-type: application/json" -X POST "$GRAFT_EDGE/api/v3/user/repos" \
    -d "{\"name\":\"$NAME\",\"private\":false,\"auto_init\":false}" | jq -r '.id // empty')
  [ -n "$id" ] || { echo "$RUN: creating m2b/$NAME failed" >&2; exit 1; }
  echo "ROW_REPO=$id" >"$W/row.env"; CREATED=$id
fi
set -a; . "$W/row.env"; set +a
# A created row repository is the row's snapshot repository too, so the row ends on its restore plan (vault9's
# 17:39Z start ran without SNAP_REPOS, which skips the snapshot and the end below).
[ -n "$CREATED" ] && export SNAP_REPOS=${SNAP_REPOS:-$CREATED}
# The `Names` shard holding the row repository's `RepoOwner` row (`graftyard_identity::name_shard`, `NameKey::Repo`):
# `restore plan` keeps a repository only when the vault holds that row.
OWNER_CHAIN=names:$(python3 -c "import hashlib, sys; h = hashlib.sha256(b'graftyard/names/repo/' + int(sys.argv[1]).to_bytes(8, 'big', signed=True)).digest(); print(int.from_bytes(h[:4], 'big') % 1024)" "$ROW_REPO")
T0=${T0:-$(date +%s)}; DEADLINE=$((T0 + ${HARD_MIN:-150} * 60))
export HARD=$(date -u -d "@$DEADLINE" +%H:%M) HARD_EPOCH=$DEADLINE
OWNER_TOKEN_SCRUB=$(cut -d' ' -f1 "$HOME/.graft-m2b/tokens.txt" | head -1)
scrub() { sed -E -e "s/$CLOUDFLARE_ACCOUNT_ID/<install-account>/g" -e "s/$CLOUDFLARE_VAULT_ACCOUNT_ID/<vault-account>/g" \
  -e "s/$CF_WORKERS_SUBDOMAIN/<sub>/g" -e "s#$HOME/#~/#g" -e "s/${OWNER_TOKEN_SCRUB:-x^}/<token>/g"; }
say() { echo "$(date -u +%FT%TZ) $*" | scrub >>"$O/row.log"; }
row() { say "step $1"; bash tests/m7/wp15/bf87row.sh "$1" >/dev/null 2>&1; local rc=$?; say "step $1 exit $rc"; return $rc; }
# A phase's git retries (a connection that never opened, `bf87.mjs`'s `git`) go to row.log as well as its own log.
mjs() { local p=$1 out rc; shift; out=$(node tests/m7/wp15/bf87.mjs "$p" "$@" 2>&1); rc=$?; out=$(scrub <<<"$out")
  printf '%s\n' "$out" >>"$O/$p.jsonl"; grep '"retry"' <<<"$out" | while read -r l; do say "git retry ($p): $l"; done
  tail -1 <<<"$out"; return $rc; }
stopping() { local s; s=$(bash tests/m7/wp15/bf87row.sh spend 2>&1 | tail -3); say "spend: $(echo "$s" | tr '\n' ' ')"
  grep -q "^STOP" <<<"$s" || [ "$(date +%s)" -ge "$DEADLINE" ]; }
# The restore plan over the vault as it stands, pulled incrementally into $W/pull (`r2.py pull` skips what it holds):
# true once it holds every SNAP_REPOS repository and none of those is stuck. Other chains stuck are logged and kept in
# the results' whole-plan check (vault9's repo:65564 was stuck in a plan that held every row repository, F352).
plan() {
  # Vault8's teardown filled the disk in this pull (about 4 GB for its vault) and lost the plan.
  local free; free=$(df --output=avail -B1G "$HOME" | tail -1 | tr -d ' ')
  [ "$free" -ge "${PLAN_MIN_GB:-8}" ] || { say "restore plan skipped: ${free} GB free, under ${PLAN_MIN_GB:-8}"; return 1; }
  { R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py $VAULT pull \
      "$W/pull" state/ feed/ entries/ stripped/ snapshot/
    target/release/graftyard restore plan --cutoff "$(date +%s000)" --dir "$W/pull" --out "$O/restore-plan.json"
    echo "restore plan exit $?"
    jq -r '.chains | to_entries[] | select(.value.stuck) | "stuck \(.key): \(.value.stuck)"' "$O/restore-plan.json"
  } 2>&1 | scrub >"$O/restore-plan.log"
  say "restore plan: $(grep -m1 '^read ' "$O/restore-plan.log"); $(grep -c '^stuck' "$O/restore-plan.log") stuck"
  [ -n "${SNAP_REPOS:-}" ] && jq -e --arg rs "$SNAP_REPOS" '. as $p
    | all($rs | split(",")[]; $p.chains["repo:" + .] | . != null and .stuck == null)' "$O/restore-plan.json" >/dev/null
}
REAPER=; PLANNER=; SAMPLER=
stop_children() {
  [ -n "$REAPER" ] && kill "$REAPER" 2>/dev/null
  [ -n "$SAMPLER" ] && kill "$SAMPLER" 2>/dev/null
  [ -n "$PLANNER" ] && { pkill -P "$PLANNER" 2>/dev/null; kill "$PLANNER" 2>/dev/null; wait "$PLANNER" 2>/dev/null; }
}
# Runs once, in the hand-off's unit (teardown.sh), with INT and TERM ignored.
teardown() {
  say "teardown begins"
  stop_children
  row vaultcronoff
  row vaultsnap
  # The restore plan over the vault as it stands (the lead's GO for the third rerun): which chains it restores to now.
  plan
  # F342's evidence: how the owner row's shard reached the vault (the walk's fill, `listed`, or the feed's cursor), its
  # `entries/` fills from 1, and whether the plan keeps the row repository, which needs its `RepoOwner` row.
  { jq -c --arg o "$OWNER_CHAIN" '{chain: $o, listed: (.listed // {})[$o], feed_cursor: .feed.cursors[$o], backfill: .backfill[$o],
      walk: .walk, walked: .walked, listed_chains: (.listed // {} | length), feed_chains: (.feed.cursors | length)}' "$W/pull/state/vault"
    echo "fills: $(ls "$W/pull/entries/$OWNER_CHAIN" 2>/dev/null | tr '\n' ' ')"
    echo "plan: $(jq -c --arg o "$OWNER_CHAIN" --arg r "repo:$ROW_REPO" '{owner_shard: .chains[$o] | (. // null) | if . then {first, index, stuck} else null end,
      row_repo: .chains[$r] | (. // null) | if . then {first, index, stuck} else null end, chains: (.chains | length)}' "$O/restore-plan.json")"
  } 2>&1 | scrub >"$O/owner-row.log"
  rm -rf "$W/pull"
  say "owner row: $(tr '\n' ' ' <"$O/owner-row.log")"
  row siteoff; row revert; row vaultoff; row exportoff
  for n in 1 2 3; do row sweep && break; sleep 30; done
  # The read-back: scripts, containers running, buckets and queues by prefix on both accounts.
  { a() { curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID$1"; }
    v() { curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_VAULT_API_TOKEN" "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_VAULT_ACCOUNT_ID$1"; }
    echo "install scripts graft-m2b*: $(a '/workers/scripts' | jq -c '[.result[].id | select(startswith("graft-m2b"))]')"
    echo "install buckets graft-m2b*: $(a '/r2/buckets?per_page=1000' | jq -c '[.result.buckets[].name | select(startswith("graft-m2b"))]')"
    echo "install queues graft-m2b*: $(a '/queues?per_page=1000' | jq -c '[.result[]?.queue_name | select(startswith("graft-m2b"))]')"
    echo "vault scripts graft-m2b*: $(v '/workers/scripts' | jq -c '[.result[].id | select(startswith("graft-m2b"))]')"
    echo "vault buckets graft-m2b*: $(v '/r2/buckets?per_page=1000' | jq -c '[.result.buckets[].name | select(startswith("graft-m2b"))]')"
    echo "vault2 lock: $(R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py $VAULT lock-get 2>&1 | tail -1)"
    echo "edge: $(bash tests/m7/wp15/bf87row.sh state 2>&1 | grep -m1 graft-m2b-edge)"
    echo "sites: $(source tests/fanout/live.sh; for s in a b c; do echo -n "$s $(live_settings graft-m2b-site-$s | jq -c '[.result.bindings[] | select(.type == "plain_text") | .name] - ["SITE_ID","GRAFTYARD_INSTALL","GRAFTYARD_SITES","GRAFTYARD_CUSTOMER_KEY"]') "; done)"
  } 2>&1 | scrub >"$O/readback.log"
  python3 tests/m7/wp15/bf87vlog.py $VAULT $(( ($(date +%s) - T0) / 60 + 10 )) "$W/vlog.jsonl" >"$O/vlog-final.json" 2>&1
  # trygap.py's inputs in the raw directory: the vault's events, its samples (already there) and the edge's copy reads.
  scrub <"$W/vlog.jsonl" >"$O/vlog-events.jsonl"
  python3 tests/m7/wp15/bf87reads.py graft-m2b-edge "$(( T0 * 1000 ))" "$O/edge-reads.jsonl" 2>&1 | scrub | sed 's/^/reads: /' >>"$O/row.log"
  say "spend final: $(bash tests/m7/wp15/bf87row.sh spend 2>&1 | tail -2 | tr '\n' ' ')"
  say "teardown done"
}
teardown_mode
teardown_on_exit "$0" RUN VAULT NAME STOP SNAP_REPOS HARD_MIN T0 BURST_REPOS BURST_MIN

say "row begins from $(git rev-parse --short HEAD), stop \$$STOP, hard $HARD, repo $ROW_REPO, owner row in $OWNER_CHAIN"
[ -n "$CREATED" ] && say "row repository m2b/$NAME created: repo:$ROW_REPO"
say "SNAP_REPOS=${SNAP_REPOS:-unset}"
row state || exit 1
row image || exit 1
# The reaper: every old network's shard down, the row's kept.
( while true; do KEEP_NETS=$ROW_REPO GRAFT_EDGE=$GRAFT_EDGE INSTALL=graft-m2b BED_TOKEN_FILE=$HOME/.graft-m2b/bed.token \
    python3 tests/fanout/teardown.py --all-nets 2>&1 | tail -1 | scrub | sed "s/^/$(date -u +%FT%TZ) /" >>"$O/reaper.log"; sleep 60; done ) &
REAPER=$!
row exportbucket || exit 1
FEED1=0 row site1 || exit 1
mjs windows || exit 1
mjs started || exit 1
mjs seed || exit 1
# Clause 3's large packs, archived before the feed starts, so the backfill names them as owed copies.
mjs big || say "the large pushes failed: clause 3 may have no copy to suspend"
# F241's condition: the chain's first stored index past its Start before the feed starts, archived by ticks.
for n in $(seq 30); do mjs past >/dev/null && break; mjs tick >/dev/null; sleep 60; stopping && exit 3; done
mjs past || { say "the chain never archived past its Start"; exit 1; }
row site1b || exit 1
row edge || exit 1
row vaultrel || exit 1
row vault || exit 1
VAULT_AT=$(date +%s); burst=0
# The try rule's owed sets (trygap.py's samples.jsonl): `state/vault` every 120 s from the vault's start. vault12 ran
# no sampler and could not be judged by the full count, so the row refuses to go on without a first sample.
# The first sample waits for the vault's first pass, up to FIRST_PASS_MIN (20) minutes after `vault init`: a new
# vault's crons take minutes to start (vault13's first start stopped at 120 s with no pass yet).
python3 tests/m7/wp15/bf87sample.py "$VAULT" "$O/samples.jsonl" "$W" 2>>"$W/sampler.err" & SAMPLER=$!
first_sample "$O/samples.jsonl" "$SAMPLER" $(( ${FIRST_PASS_MIN:-20} * 60 )); rc=$?
case $rc in
  1) say "STOP: no vault pass ${FIRST_PASS_MIN:-20} minutes after vault init (state/vault never written)"; exit 1 ;;
  2) say "STOP: the state sampler exited before its first sample: $(tail -c 300 "$W/sampler.err" | scrub)"; exit 1 ;;
  3) exit 3 ;;
esac
say "sampler: first sample $(tail -1 "$O/samples.jsonl" | jq -c '{t, owed, turns}')"
mjs token >/dev/null
# Vault7: the old row repositories' snapshots past their stripped entries, forced once the vault is on, so their
# `Archived` reaches it from the log.
OLD_SNAPS=$(echo "${SNAP_REPOS:-}" | tr ',' '\n' | grep -vx "$ROW_REPO" | paste -sd,)
[ -n "$OLD_SNAPS" ] && { SNAP_REPOS=$OLD_SNAPS mjs snap || say "the old row repositories' snapshots failed"; }
mjs push || exit 1
row site2 || exit 1
cut=0; ticks=0; high=0; n=0; done_at=0; snapped=0; planned=0
while :; do
  n=$((n + 1))
  mjs watch >/dev/null; mjs fold >/dev/null
  # The clocks: the doomed entries come due, `ref_log` prunes the cut, a run plans the expiry (bf87.md, ticks).
  el=$(( $(date +%s) - T0 ))
  [ $cut = 0 ] && [ $n -ge 9 ] && { mjs cut >/dev/null; cut=$(date +%s); }
  [ $cut -gt 0 ] && [ $ticks -lt 4 ] && [ $(( $(date +%s) - cut )) -ge $(( (ticks + 1) * 600 + 60 )) ] && { mjs tick >/dev/null; ticks=$((ticks + 1)); }
  # Vault7: after the last tick, the row repository's last write, a snapshot past every entry a collect can strip.
  [ -n "${SNAP_REPOS:-}" ] && [ $snapped = 0 ] && [ $ticks -ge 4 ] && { SNAP_REPOS=$ROW_REPO mjs snap >/dev/null && snapped=1 || say "the row's snapshot failed"; }
  [ -n "${BURST_REPOS:-}" ] && [ $burst = 0 ] && [ $(( $(date +%s) - VAULT_AT )) -ge $(( ${BURST_MIN:-60} * 60 )) ] &&
    { burst=1; b=$(mjs burst)
      say "burst: $(jq -c '{burst, stopped, forced: ([.forced[]] | group_by(.) | map({(.[0] | tostring): length}) | add)}' <<<"$b" 2>/dev/null || echo "$b")"; }
  # Shards outside the row network: the reaper's to tear down within a minute; any for 5 minutes is the stop.
  r=$(KEEP_NET=$ROW_REPO bash tests/m7/wp15/bf87row.sh running 2>/dev/null | tail -1)
  [ "${r:-0}" -gt 0 ] && high=$((high + 1)) || high=0
  say "watch $n running=${r:-?} high=$high"
  [ $high -ge 5 ] && { say "STOP: shards outside the row network for 5 minutes"; exit 3; }
  if [ $((n % 5)) = 0 ]; then
    python3 tests/m7/wp15/bf87vlog.py $VAULT $((el / 60 + 5)) "$W/vlog.jsonl" 2>&1 | scrub >>"$O/vlog.jsonl"
    # Row 9: clause 1 fails on any `exceededCpu` or `exception`, and the row 9 line on any pass that logs `lost`.
    jq -e '.bad > 0' <<<"$(tail -1 "$O/vlog.jsonl")" >/dev/null 2>&1 && { say "STOP: clause 1, an invocation ended exceededCpu or exception"; exit 3; }
    lost=$(jq -r 'select(.msg | startswith("vault pass")) | select(.msg | test(" lost( |$)")) | .t' "$W/vlog.jsonl" 2>/dev/null | head -3 | tr '\n' ' ')
    [ -n "$lost" ] && { say "LOST at $lost: STOP, the row 9 line fails"; exit 3; }
    # R2 provider errors (vault12: 13 passes failed on `put` 10043 as its burst landed), apart from the try rule, which
    # counts working passes only: each failed pass line naming an R2 error code, once.
    jq -r 'select(.msg | startswith("vault pass failed")) | select(.msg | test("\\((100[0-9]{2})\\)")) | "\(.t) \(.msg[0:160])"' \
      "$W/vlog.jsonl" 2>/dev/null | while read -r l; do grep -qxF "r2 error: $l" "$O/r2-errors.log" 2>/dev/null || echo "r2 error: $l" >>"$O/r2-errors.log"; done
    [ -s "$O/r2-errors.log" ] && say "r2 errors so far: $(wc -l <"$O/r2-errors.log"), last $(tail -1 "$O/r2-errors.log" | cut -c12-80)"
    # Stop rather than run a row the try rule can't judge: the sampler died or stopped writing.
    if sample_stale "$O/samples.jsonl" 600; then
      say "STOP: no state sample for 10 minutes: $(tail -c 300 "$W/sampler.err" | scrub)"; exit 3
    fi
    R2_ACCOUNT=$CLOUDFLARE_VAULT_ACCOUNT_ID R2_TOKEN_VAR=CLOUDFLARE_VAULT_API_TOKEN python3 tests/m5/vaulthosted/r2.py $VAULT get state/vault "$W/state.json" >/dev/null 2>&1 &&
      jq -c --arg r "$ROW_REPO" --arg o "$OWNER_CHAIN" --arg t "$(date -u +%T)" '{t: $t, owed: (.copies | length), copying: ([.copying // [] | if type == "array" then .[] else . end | {key, len, parts: (.parts | length)}]),
        owner: {chain: $o, cursor: .feed.cursors[$o], backfill: .backfill[$o], listed: (.listed // {})[$o]}, walk: .walk, walked: .walked,
        backfill: .backfill["repo:\($r)"], windows: (.windows["repo:\($r)"] != null), inlined: (.inlined["repo:\($r)"] // [] | length),
        deferred: (.deferred["repo:\($r)"] // [] | length), strip: (.strip // {} | keys), missed, feed: .feed.last}' "$W/state.json" >>"$O/vault-state.jsonl"
    stopping && exit 3
    # Vault6's early stop (the lead's GO): $1.50 spent and the row repository's backfill not started yet. A TO_HARD
    # row skips it (vault12 ended there at 16:34Z, 46 minutes before its hard stop).
    spent=$(grep -o 'the row \$[0-9.]*' "$O/row.log" | tail -1 | tr -dc '0-9.')
    if [ -z "${TO_HARD:-}" ] && python3 -c "import sys; sys.exit(0 if float('${spent:-0}') >= ${EARLY_STOP:-1.5} else 1)" &&
        jq -e --arg r "repo:$ROW_REPO" '(.backfill[$r] != null and .backfill[$r].next == 1)
          or (.backfill[$r] == null and .feed.cursors[$r] == null)' "$W/state.json" >/dev/null; then
      say "STOP: \$$spent spent before repo:$ROW_REPO's backfill started"; exit 3
    fi
    tail -1 "$O/vault-state.jsonl" | scrub | sed 's/^/state /' | while read -r l; do say "$l"; done
    # Done once the vault owes nothing and holds a stripped copy (or the clauses can no longer change).
    stripped=$(curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_VAULT_API_TOKEN" \
      "https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_VAULT_ACCOUNT_ID/r2/buckets/$VAULT/objects?prefix=stripped/&per_page=100" | jq -r '[.result[]?.key] | join(" ")')
    say "stripped: ${stripped:-none}"
    # And once the vault holds the row repository's owner row, whose `Names` shard the restore plan needs to keep it:
    # carried by the feed, or filled to its commit by the chain list's walk (F342, `listed`).
    if [ -z "${TO_HARD:-}" ] && [ -n "$stripped" ] && jq -e --arg o "$OWNER_CHAIN" '(.copies | length) == 0 and (.copying // [] | length) == 0
        and (.feed.cursors[$o] != null or (.listed // {})[$o] != null) and .backfill[$o] == null' "$W/state.json" >/dev/null; then
      [ $done_at = 0 ] && done_at=$(date +%s)
      # One more probe round after the strip, for the restore plan and the log read.
      [ $(( $(date +%s) - done_at )) -ge 300 ] && { say "every clause answered"; exit 0; }
    fi
    # Vault7's end: every row repository's backfill done and its own copies (clause 2 as the lead scoped it: its
    # snapshot copies and its network's packs, owed or in flight) at 0, then a restore plan over the vault holds every
    # one with none of them stuck. The plan runs beside the loop (its first pull takes about 45 minutes),
    # incrementally, and again at most every 20 minutes.
    if [ -n "${TO_HARD:-}" ]; then
      :
    elif [ -n "${SNAP_REPOS:-}" ]; then
      [ -f "$W/plan.rc" ] && [ "$(cat "$W/plan.rc")" = 0 ] && { say "every row repository is in the restore plan, none of them stuck"; exit 0; }
      # Row 9: and the vault's feed past the row chain's last GC run, so 0 owed is after that run's live pack.
      lastgc=$(jq -R 'fromjson? | .gc.runs[]?.i' "$O/watch.jsonl" 2>/dev/null | sort -n | tail -1)
      # `kill -0 0` signals this process group and succeeds, so an unset PLANNER is tested apart (vault10's plan never
      # started).
      if [ $snapped = 1 ] && { [ -z "$PLANNER" ] || ! kill -0 "$PLANNER" 2>/dev/null; } &&
          [ $(( $(date +%s) - planned )) -ge 1200 ] &&
          jq -e --arg r "repo:$ROW_REPO" --argjson g "${lastgc:-0}" '(.feed.cursors[$r] // 0) >= $g' "$W/state.json" >/dev/null &&
          jq -e --arg rs "$SNAP_REPOS" '. as $s
          | all($rs | split(",")[]; . as $id | "repo:\($id)" as $k | (($s.networks // {})[$id] // ($id | tonumber)) as $n
            | ($s.backfill[$k] == null)
            and ([$s.copies[], ($s.copying // [])[].copy | select(.snapshot.chain? == $k or .pack.network? == $n)]
              | length) == 0)' "$W/state.json" >/dev/null; then
        planned=$(date +%s); rm -f "$W/plan.rc"
        ( plan; echo $? >"$W/plan.rc" ) & PLANNER=$!
      fi
    elif jq -e --arg o "$OWNER_CHAIN" --arg r "repo:$ROW_REPO" '.backfill[$r] == null and .feed.cursors[$r] != null
        and (.deferred // {})[$r] == null and (.feed.cursors[$o] != null or (.listed // {})[$o] != null)
        and .backfill[$o] == null' "$W/state.json" >/dev/null; then
      say "the row repository's backfill is done and its owner row held"; exit 0
    fi
  fi
  [ "$(date +%s)" -ge "$DEADLINE" ] && { say "STOP: hard stop"; exit 3; }
  sleep 50
done
