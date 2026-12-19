#!/usr/bin/env bash
# LR-8's teardown (`build/BUILD-PLAN.md`, M8-WP8): everything the docs-only tester made, found by name alone, so it runs
# from any orb whatever state the tester's machine is in. The tester names every Cloudflare resource with the prefix
# (graft-m8lr8) and serves the install on the host (git-lr8.graftyard.dev); the zone itself stays.
#   set -a; . ~/.env; set +a; bash tests/m8/lr8/teardown.sh [prefix] [host]
# In order: the install account's scripts (their queue consumers first), container applications, buckets (emptied),
# queues, Workflows, the host's custom domains, the zone's rate rules and Actions OIDC rule when they name the host, the
# Secrets Store's secrets under the prefix or the install's `graftyard-<install>-` names, API tokens under the prefix;
# then the vault and runner accounts' scripts and buckets under the prefix. Ends with a read-back that exits 1 naming
# anything left.
set -uo pipefail
P=${1:-graft-m8lr8}; HOST=${2:-git-lr8.graftyard.dev}
cd "$(dirname "$0")/../../.." || exit 1
# Production (graft-prod, git.graftyard.dev) shares this account and zone: refused before any call.
python3 tests/fanout/prodguard.py "$P" "$HOST" "mcp.$HOST" ${EXTRA_SECRETS:-} || exit 3
CF=https://api.cloudflare.com/client/v4
api() { local p=$1; shift; curl -s -m 60 -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" "$CF$p" "$@"; }
acct() { local p=$1; shift; api "/accounts/$CLOUDFLARE_ACCOUNT_ID$p" "$@"; }

# Scripts, containers, buckets and queues, with retries and a read-back: the restore pair's teardown.
bash tests/m7/wp7/teardown.sh "$P" /dev/null http://127.0.0.1:9 2>&1 | grep -v "teardown.py" || true

for w in $(acct "/workflows?per_page=100" | jq -r --arg p "$P" '.result[]? | select(.name | startswith($p)) | .name'); do
  acct "/workflows/$w" -X DELETE | jq -c --arg w "$w" '{workflow: $w, deleted: .success}'
done
for d in $(acct "/workers/domains?hostname=$HOST" | jq -r '.result[]?.id'); do
  acct "/workers/domains/$d" -X DELETE -o /dev/null -w '{"custom_domain_deleted": %{http_code}}\n'
done
for d in $(acct "/workers/domains?hostname=mcp.$HOST" | jq -r '.result[]?.id'); do
  acct "/workers/domains/$d" -X DELETE -o /dev/null -w '{"mcp_custom_domain_deleted": %{http_code}}\n'
done
# The zone's rate rules, only when every rule names this host: another install's are never touched (F370).
rl=$(api "/zones/$CF_ZONE_ID/rulesets/phases/http_ratelimit/entrypoint")
if jq -e '.success and (.result.rules | length > 0)' >/dev/null <<<"$rl"; then
  if jq -e --arg h "$HOST" 'all(.result.rules[]; .expression | contains("\"" + $h + "\""))' >/dev/null <<<"$rl"; then
    api "/zones/$CF_ZONE_ID/rulesets/$(jq -r .result.id <<<"$rl")" -X DELETE -o /dev/null -w '{"ratelimit_entrypoint_deleted": %{http_code}}\n'
  else
    echo "{\"ratelimit_entrypoint\": \"kept: a rule names another host\"}"
  fi
fi
# `graftyard oidc bic-rule`'s one rule in http_config_settings, when it names this host; the others are kept.
cs=$(api "/zones/$CF_ZONE_ID/rulesets/phases/http_config_settings/entrypoint")
if jq -e --arg h "$HOST" '.success and any(.result.rules[]?; .ref == "graftyard-oidc-bic" and (.expression | contains($h)))' >/dev/null <<<"$cs"; then
  rid=$(jq -r --arg h "$HOST" '.result.rules[] | select(.ref == "graftyard-oidc-bic" and (.expression | contains($h))) | .id' <<<"$cs")
  api "/zones/$CF_ZONE_ID/rulesets/$(jq -r .result.id <<<"$cs")/rules/$rid" -X DELETE | jq -c '{oidc_rule_deleted: .success}'
fi
# Secrets under the prefix, and genesis's two seeds, which carry the install id from the tester's install.toml, and
# EXTRA_SECRETS (space-separated), fixed names the run wrote that no other install holds, such as `alerts init`'s
# `PAGER_DEST`.
store=$(acct /secrets_store/stores | jq -r '.result[0].id // empty')
inst=$(cat "${LR8_INSTALL_ID_FILE:-/dev/null}" 2>/dev/null | tr 'A-Z' 'a-z')
if [ -n "$store" ]; then
  for s in $(acct "/secrets_store/stores/$store/secrets?per_page=100" |
      jq -r --arg p "$P" --arg i "graftyard-${inst:-none}-" --arg x " ${EXTRA_SECRETS:-} " \
        '.result[] | .name as $n | select(($n | startswith($p)) or ($n | startswith($i)) or ($x | contains(" " + $n + " "))) | "\(.id):\(.name)"'); do
    acct "/secrets_store/stores/$store/secrets/${s%%:*}" -X DELETE | jq -c --arg n "${s#*:}" '{secret: $n, deleted: .success}'
  done
fi
for t in $(acct "/tokens?per_page=50" | jq -r --arg p "$P" '.result[]? | select(.name | startswith($p)) | .id'); do
  acct "/tokens/$t" -X DELETE | jq -c '{token_deleted: .success}'
done
# The registry's images under the prefix (step 0's git shard image), which no other step removes.
for img in $(npx --prefix tests/m0 wrangler containers images list 2>/dev/null | awk -v p="$P" 'index($1, p) == 1 {print $1 ":" $2}'); do
  npx --prefix tests/m0 wrangler containers images delete "$img" 2>&1 | grep -q '^Deleted' \
    && echo "{\"image_deleted\": \"$img\"}" || echo "{\"image_left\": \"$img\"}"
done
# The side accounts: scripts and buckets under the prefix (the vault's bucket has lock rules, cleared first).
for side in VAULT RUNNER; do
  id=CLOUDFLARE_${side}_ACCOUNT_ID; tk=CLOUDFLARE_${side}_API_TOKEN
  [ -n "${!id:-}" ] && [ -n "${!tk:-}" ] || continue
  sapi() { local p=$1; shift; curl -s -m 60 -H "Authorization: Bearer ${!tk}" "$CF/accounts/${!id}$p" "$@"; }
  for s in $(sapi /workers/scripts | jq -r --arg p "$P" '.result[]?.id | select(startswith($p))'); do
    sapi "/workers/scripts/$s?force=true" -X DELETE | jq -c --arg s "$s" --arg a "$side" '{account: $a, script: $s, deleted: .success}'
  done
  for a in $(sapi /containers/applications | jq -r --arg p "$P" '.result[]? | select(.name | startswith($p)) | .id'); do
    sapi "/containers/applications/$a" -X DELETE | jq -c --arg a "$side" '{account: $a, container_app_deleted: .success}'
  done
  for b in $(sapi "/r2/buckets?per_page=1000" | jq -r --arg p "$P" '.result.buckets[]? | select(.name | startswith($p)) | .name'); do
    r2() { R2_ACCOUNT=${!id} R2_TOKEN_VAR=$tk python3 tests/m5/vaulthosted/r2.py "$b" "$@" 2>&1 | tail -1; }
    echo "$side $b: $(r2 lock-clear) $(r2 empty) $(r2 bucket-delete)"
  done
done
sleep 5
left=$(jq -nc \
  --argjson scripts "$(acct /workers/scripts | jq -c --arg p "$P" '[.result[]?.id | select(startswith($p))]')" \
  --argjson containers "$(acct /containers/applications | jq -c --arg p "$P" '[.result[]?.name | select(startswith($p))]')" \
  --argjson buckets "$(acct "/r2/buckets?per_page=1000" | jq -c --arg p "$P" '[.result.buckets[]?.name | select(startswith($p))]')" \
  --argjson queues "$(acct "/queues?per_page=1000" | jq -c --arg p "$P" '[.result[]?.queue_name | select(startswith($p))]')" \
  --argjson workflows "$(acct "/workflows?per_page=100" | jq -c --arg p "$P" '[.result[]?.name | select(startswith($p))]')" \
  --argjson domains "$(acct "/workers/domains?hostname=$HOST" | jq -c '[.result[]?.hostname]')" \
  --argjson tokens "$(acct "/tokens?per_page=50" | jq -c --arg p "$P" '[.result[]?.name | select(startswith($p))]')" \
  '$ARGS.named')
echo "read-back: $left"
jq -e 'all(.[]; . == [])' >/dev/null <<<"$left" || { echo "LEFT after LR-8's teardown"; exit 1; }
