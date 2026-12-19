#!/usr/bin/env bash
# M7-WP7's hosted restore row (`tests/m7/results/m7-wp7-restore.md`): one install of the pair torn down, in
# `deploy/install/README.md`'s order as tests/m7/hosted/bf64.sh does: its git shards (teardown.py --sweep through the
# test edge), queue consumers, scripts (force), container applications, buckets (emptied first), queues; then a
# read-back of every kind by prefix, which exits 1 naming what is left when anything is. A script, bucket or queue
# delete that fails is tried 3 more times, 10 s apart (TEARDOWN_RETRY_SLEEP): graft-m7l's fourth start (2026-12-08)
# left its source's queue `prsync-c` after one failed delete and still exited 0. `vault` instead tears down the vault
# account's bucket (lock rules cleared, emptied, deleted) and script.
#   bash tests/m7/wp7/teardown.sh <prefix> <bed token file> <edge url>   e.g. graft-m7r-src
#   bash tests/m7/wp7/teardown.sh vault <bucket> <script>                 under CLOUDFLARE_VAULT_*
set -uo pipefail
P=${1:?prefix}
# The production install shares this account under graft-prod: its prefix, or a vault bucket or script under it, is
# refused before any call (tests/fanout/prodguard.py).
if [ "$P" = vault ]; then python3 tests/fanout/prodguard.py "${2:?bucket}" "${3:?script}"; else python3 tests/fanout/prodguard.py "$P"; fi || exit 3
# Every API call is bounded: 20 s to connect and 90 s in all, so a connection the network black-holes fails instead of
# hanging the teardown (LR-8, 2026-12-19: a container delete sat for minutes on one with 1 byte acked, backoff 9). A
# timeout or a connect failure is tried again, up to 3 times 5 s apart; every call here is a read or an idempotent
# DELETE, so sending one twice changes nothing.
cf() { curl -s --connect-timeout 20 --max-time 90 --retry 3 --retry-delay 5 --retry-connrefused --retry-all-errors "$@"; }
if [ "$P" = vault ]; then
  A=$CLOUDFLARE_VAULT_ACCOUNT_ID; T=CLOUDFLARE_VAULT_API_TOKEN; B=${2:?bucket}; S=${3:?script}
  r2() { R2_ACCOUNT=$A R2_TOKEN_VAR=$T python3 tests/m5/vaulthosted/r2.py "$B" "$@" | tail -1; }
  # The script first, so its pull cron writes nothing after the empty (graft-m7p's bucket kept one `feed/` object), and
  # the empty twice when an object refused its delete.
  cf -X DELETE -H "Authorization: Bearer ${!T}" "https://api.cloudflare.com/client/v4/accounts/$A/workers/scripts/$S?force=true" |
    jq -c --arg s "$S" '{script: $s, deleted: .success, errors: [.errors[]?.code]}'
  r2 lock-clear; r2 empty | tee /dev/stderr | grep -q '"left": 0' || { sleep 10; r2 empty; }; r2 bucket-delete
  sleep 5
  cf -H "Authorization: Bearer ${!T}" "https://api.cloudflare.com/client/v4/accounts/$A/r2/buckets?per_page=1000" |
    jq -c --arg b "$B" '{vault_bucket_left: [.result.buckets[].name | select(. == $b)]}'
  cf -H "Authorization: Bearer ${!T}" "https://api.cloudflare.com/client/v4/accounts/$A/workers/scripts" |
    jq -c --arg s "$S" '{vault_script_left: [.result[].id | select(. == $s)]}'
  exit 0
fi
TOK=${2:?bed token file}; EDGE=${3:?edge url}
A=$CLOUDFLARE_ACCOUNT_ID
api() { local p=$1; shift; cf -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "https://api.cloudflare.com/client/v4/accounts/$A$p" "$@"; }
# `again <label> <cmd...>`: the delete, then up to 3 more times while its answer is not a success (an API `success`
# true, or R2's 200 or 204 for a bucket).
again() {
  local label=$1 try o; shift
  for try in 1 2 3 4; do
    o=$("$@"); echo "$o"
    jq -e '.success == true or .bucket_delete == 200 or .bucket_delete == 204' <<<"$o" >/dev/null 2>&1 && return 0
    [ $try = 4 ] || { echo "$label: delete failed, again in ${TEARDOWN_RETRY_SLEEP:-10} s" >&2; sleep "${TEARDOWN_RETRY_SLEEP:-10}"; }
  done
  return 1
}
INSTALL=$P GRAFT_EDGE=$EDGE BED_TOKEN_FILE=$TOK python3 tests/fanout/teardown.py --sweep 2>&1 | tail -3
queues() { api "/queues?per_page=1000" | jq -r --arg p "$P" '.result[] | select(.queue_name | startswith($p)) | .queue_id'; }
for q in $(queues); do
  for c in $(api "/queues/$q/consumers" | jq -r '.result[]?.consumer_id'); do api "/queues/$q/consumers/$c" -X DELETE | jq -c '{consumer_deleted: .success}'; done
done
for s in $(api /workers/scripts | jq -r --arg p "$P" '.result[].id | select(startswith($p))'); do
  again "script $s" api "/workers/scripts/$s?force=true" -X DELETE | jq -c --arg s "$s" '{script: $s, deleted: .success, errors: [.errors[]?.code]}'
done
for a in $(api /containers/applications | jq -r --arg p "$P" '.result[] | select(.name | startswith($p)) | .id'); do
  again "container application $a" api "/containers/applications/$a" -X DELETE | jq -c '{container_app_deleted: .success}'
done
# Each bucket emptied twice when the first empty did not print `"left": 0`, as the vault's: on graft-m7r2 the source's
# export bucket's empty died on a read timeout, its delete answered 10008 (not empty), and the bucket was left.
r2() { R2_ACCOUNT=$A R2_TOKEN_VAR=CLOUDFLARE_API_TOKEN python3 tests/m5/vaulthosted/r2.py "$@" 2>&1 | tail -1; }
for b in $(api "/r2/buckets?per_page=1000" | jq -r --arg p "$P" '.result.buckets[] | select(.name | startswith($p)) | .name'); do
  o=$(r2 "$b" empty); echo "$b: $o"
  grep -q '"left": 0' <<<"$o" || { sleep 10; echo "$b: second empty $(r2 "$b" empty)"; }
  again "bucket $b" r2 "$b" bucket-delete | sed "s|^|$b: |"
done
for q in $(queues); do again "queue $q" api "/queues/$q" -X DELETE | jq -c '{queue_deleted: .success}'; done
sleep 10
# The read-back: each kind's names under the prefix, or "unreadable" when the list did not parse; anything left, or a
# kind that could not be read, fails the teardown loudly.
rb() { # $1 kind, $2 path, $3 jq names
  local o; o=$(api "$2" | jq -c --arg p "$P" "[$3 | select(startswith(\$p))]" 2>/dev/null) && [ -n "$o" ] || o='"unreadable"'
  echo "$1 $o"
}
rs=$(rb scripts /workers/scripts '.result[].id'; rb containers /containers/applications '.result[].name'
  rb buckets "/r2/buckets?per_page=1000" '.result.buckets[].name'; rb queues "/queues?per_page=1000" '.result[].queue_name')
echo "read-back $P: $(tr '\n' ' ' <<<"$rs")"
bad=$(grep -v ' \[\]$' <<<"$rs")
[ -z "$bad" ] || { echo "LEFT after the teardown of $P:"; sed 's/^/  /' <<<"$bad"; exit 1; }
