#!/usr/bin/env bash
# G32's hosted smoke on graft-m3f (`tests/oraclebed/README.md`, "The ssh oracle", hosted): deploy keys and protocol v0
# fetch over the public `ssh.graftyard.dev` (Spectrum → graft-m3f-edge → a site's sshfront), with stock gh-equivalent
# REST calls and stock OpenSSH and git. As m3-member, on a new private repository `m3-member/g32-<tag>`:
#   1. `POST /repos/{o}/{r}/keys` a read-only key and a write key (the routes `gh repo deploy-key add` calls), `GET` both
#      back, and the same key again answered 422;
#   2. a clone over SSH with each key; the read-only key's push refused; the write key's push landed and read back over
#      HTTPS (`GET git/ref`);
#   3. protocol v0: a clone, a fetch of a new commit from a clone holding 40 commits the edge lacks, a shallow clone;
#   4. `DELETE` the write key: it is refused after, and the read-only key still reads; then the read-only key deleted.
# The PAT reaches curl through a header file, never argv. One line per step, `ok` or `FAIL`; exits 1 on any FAIL.
#   GRAFT_EDGE=<edge> HOST=ssh.graftyard.dev tests/m8/hosted/g32-smoke.sh <state dir> <tag>
set -uo pipefail
state=${1:?state}; tag=${2:?tag}
EDGE=${GRAFT_EDGE:?}; HOST=${HOST:?}
umask 077
w=$(mktemp -d); trap 'rm -rf "$w"' EXIT
fails=0
log() { echo "$(date -u +%FT%T.%3NZ) $*"; }
ok() { log "ok $1"; }
bad() { log "FAIL $1: $(head -c 300 <<<"$2" | tr '\n' ' ')"; fails=$((fails + 1)); }
awk '$1=="member"{print $2}' "$state/m3-tokens.txt" >"$w/pat"
printf 'Authorization: token %s\nUser-Agent: graftyard-g32-smoke\ncontent-type: application/json\n' "$(cat "$w/pat")" >"$w/h"
rm -f "$w/pat"
api() { curl -sS -m 120 -o "$w/body" -w '%{http_code}' -H @"$w/h" -X "$1" "$EDGE/api/v3$2" ${3:+--data-binary "$3"}; }
. "$(dirname "$0")/../../m6/hosted/ssh-ports.sh" "$w/ports.txt"
for k in ro rw; do ssh-keygen -q -t ed25519 -N '' -C "g32-$tag-$k" -f "$w/$k"; done
git_as() {
  local k=$1; shift
  GIT_SSH_COMMAND="ssh -i $w/$k -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile=$w/known -o BatchMode=yes -o ConnectTimeout=30 $SSH_DIAL" \
    GIT_TERMINAL_PROMPT=0 git -c user.name=g32 -c user.email=g32@x "$@" 2>&1
}
commit_in() { git -C "$1" -c user.name=g32 -c user.email=g32@x commit -q --allow-empty -m "$2" && git -C "$1" rev-parse HEAD; }
R=m3-member/g32-$tag; U="git@$HOST:$R.git"

code=$(api POST /user/repos "{\"name\":\"g32-$tag\",\"private\":true,\"auto_init\":true}")
[ "$code" = 201 ] && ok "create private $R" || { bad "create private $R" "$code $(cat "$w/body")"; exit 1; }
add() { api POST "/repos/$R/keys" "{\"title\":\"g32 $1\",\"key\":\"$(cat "$w/$1.pub")\",\"read_only\":$2}"; }
code=$(add ro true); [ "$code" = 201 ] && ok "add read-only deploy key" || bad "add read-only deploy key" "$code $(cat "$w/body")"
ro_id=$(jq -r .id "$w/body")
code=$(add rw false); [ "$code" = 201 ] && ok "add write deploy key" || bad "add write deploy key" "$code $(cat "$w/body")"
rw_id=$(jq -r .id "$w/body")
code=$(api GET "/repos/$R/keys")
[ "$code" = 200 ] && [ "$(jq length "$w/body")" = 2 ] && ok "list deploy keys: 2" || bad "list deploy keys" "$code $(cat "$w/body")"
code=$(add ro true); [ "$code" = 422 ] && grep -q "already in use" "$w/body" && ok "the same key again: 422" \
  || bad "the same key again" "$code $(cat "$w/body")"

out=$(git_as ro clone -q "$U" "$w/c-ro") && ok "clone over SSH, read-only key" || bad "clone over SSH, read-only key" "$out"
if [ -d "$w/c-ro/.git" ]; then
  commit_in "$w/c-ro" ro >/dev/null
  out=$(git_as ro -C "$w/c-ro" push -q "$U" HEAD:refs/heads/g32-ro) && bad "read-only key's push is refused" "$out" \
    || { grep -qi "denied\|403" <<<"$out" && ok "read-only key's push is refused" || bad "read-only key's push (no access error)" "$out"; }
fi
out=$(git_as rw clone -q "$U" "$w/c-rw") && ok "clone over SSH, write key" || bad "clone over SSH, write key" "$out"
if [ -d "$w/c-rw/.git" ]; then
  head=$(commit_in "$w/c-rw" rw)
  out=$(git_as rw -C "$w/c-rw" push -q "$U" HEAD:refs/heads/g32-rw) && ok "write key's push" || bad "write key's push" "$out"
  code=$(api GET "/repos/$R/git/ref/heads/g32-rw")
  [ "$(jq -r .object.sha "$w/body" 2>/dev/null)" = "$head" ] && ok "the push read back over HTTPS" \
    || bad "the push read back over HTTPS" "$code $(cat "$w/body")"
fi

out=$(git_as ro -c protocol.version=0 clone -q "$U" "$w/c-v0") && ok "v0 clone over SSH" || bad "v0 clone over SSH" "$out"
if [ -d "$w/c-v0/.git" ] && [ -d "$w/c-rw/.git" ]; then
  for i in $(seq 40); do commit_in "$w/c-v0" "local $i" >/dev/null; done
  v0head=$(commit_in "$w/c-rw" v0)
  git_as rw -C "$w/c-rw" push -q "$U" HEAD:refs/heads/g32-v0 >/dev/null
  out=$(git_as ro -C "$w/c-v0" -c protocol.version=0 fetch "$U" refs/heads/g32-v0:refs/remotes/v0/g32-v0)
  got=$(git -C "$w/c-v0" rev-parse -q --verify refs/remotes/v0/g32-v0)
  [ "$got" = "$v0head" ] && git -C "$w/c-v0" fsck >/dev/null 2>&1 && ok "v0 fetch over SSH past 40 local commits" \
    || bad "v0 fetch over SSH past 40 local commits" "want $v0head, got $got: $out"
fi
out=$(git_as ro -c protocol.version=0 clone -q --depth 1 "$U" "$w/c-v0s") \
  && [ "$(git -C "$w/c-v0s" rev-list --count HEAD)" = 1 ] && ok "v0 shallow clone over SSH" || bad "v0 shallow clone over SSH" "$out"

code=$(api DELETE "/repos/$R/keys/$rw_id"); [ "$code" = 204 ] && ok "delete the write key" || bad "delete the write key" "$code $(cat "$w/body")"
out=$(git_as rw ls-remote "$U") && bad "the deleted key is refused" "$out" || ok "the deleted key is refused"
out=$(git_as ro ls-remote "$U") && ok "the read-only key still reads" || bad "the read-only key still reads" "$out"
code=$(api DELETE "/repos/$R/keys/$ro_id"); [ "$code" = 204 ] && ok "delete the read-only key" || bad "delete the read-only key" "$code"
log "fails: $fails"
exit $((fails > 0))
