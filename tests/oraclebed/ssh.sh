#!/usr/bin/env bash
# oraclebed's SSH oracle (`run.sh`, local installs only): G32's deploy keys end to end. `graft-sshd`
# (`containers/ssh/server`) runs on this host against the edge's `sshfront` socket, whose props mark its calls as a
# site's SSH front, and a static `/slots` answer stands in for `keys.graft`. Unmodified gh adds a read-only and a
# write deploy key to <owner/repo> over the HTTPS host; then real git over SSH clones with each, the read-only key's
# push is refused, the write key's push lands, its push to <other> and its read of a private repository are refused, a
# protocol v0 clone, fetch and shallow clone go through, and after `gh repo deploy-key delete` the key no longer
# authenticates. Prints `ok <step>` or `FAIL <step>: <output>`.
#   GH_TOKEN_OWNER=<pat> bash tests/oraclebed/ssh.sh <host> <owner/repo> <owner/other> <edge sshfront port> <ssh port> <dir>
set -uo pipefail
HOST=$1 R=$2 OTHER=$3 EP=$4 SP=$5 W=$6
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$W/gh" "$W/slots"
export GH_CONFIG_DIR=$W/gh GH_HOST=$HOST GH_ENTERPRISE_TOKEN=$GH_TOKEN_OWNER GH_NO_UPDATE_NOTIFIER=1 GH_PROMPT_DISABLED=1
unset GH_TOKEN GITHUB_TOKEN GITHUB_ENTERPRISE_TOKEN GH_TOKEN_OWNER
fails=0
ok() { echo "ok $1"; }
bad() { echo "FAIL $1: $(head -c 400 <<<"$2" | tr '\n' ' ')"; fails=$((fails + 1)); }

(cd "$root/containers/ssh/server" && go build -o "$W/graft-sshd" .) || { echo "FAIL build graft-sshd"; exit 1; }
ssh-keygen -q -t ed25519 -N '' -C host -f "$W/host" || exit 1
python3 -c 'import json, sys; print(json.dumps({"active": "A", "slots": {"A": open(sys.argv[1]).read(), "B": ""}}))' \
  "$W/host" >"$W/slots/slots"
KP=$((SP + 1))
python3 -m http.server --bind 127.0.0.1 $KP --directory "$W/slots" >"$W/keys.log" 2>&1 & KPID=$!
GRAFT_KEYS_URL=http://127.0.0.1:$KP GRAFT_GIT_URL=http://127.0.0.1:$EP GRAFT_LISTEN=127.0.0.1:$SP \
  "$W/graft-sshd" >"$W/sshd.log" 2>&1 & SPID=$!
trap 'kill $KPID $SPID 2>/dev/null' EXIT
for _ in $(seq 120); do grep -q 'graft-sshd on' "$W/sshd.log" && break; sleep 0.5; done
grep -q 'graft-sshd on' "$W/sshd.log" || { echo "FAIL graft-sshd did not start: $(tail -3 "$W/sshd.log")"; exit 1; }
# Every git command below runs in $W or a clone under it and names its remote by URL, so none reaches another
# repository's remotes.
cd "$W" || exit 1

for k in ro rw; do ssh-keygen -q -t ed25519 -N '' -C "$k@oraclebed" -f "$W/$k" || exit 1; done
# git over SSH with key <k>: git_as <k> <git args...>
git_as() {
  local k=$1; shift
  GIT_SSH_COMMAND="ssh -i $W/$k -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -p $SP" \
    git -c user.name=ob -c user.email=ob@oraclebed.test "$@" 2>&1
}
url() { echo "ssh://git@127.0.0.1:$SP/$1.git"; }

# A repository with no `main` yet (this oracle run alone) gets one over HTTPS, so the clones below have a branch.
if ! gh api "repos/$R/git/ref/heads/main" >/dev/null 2>&1; then
  git -c init.defaultBranch=main init -q "$W/seed" && git -C "$W/seed" -c user.name=ob -c user.email=ob@oraclebed.test \
    commit -q --allow-empty -m seed && git -C "$W/seed" -c credential.helper= push -q \
    "https://x:$GH_ENTERPRISE_TOKEN@$HOST/$R.git" HEAD:refs/heads/main || echo "FAIL seed $R main"
fi
out=$(gh repo deploy-key add "$W/ro.pub" -R "$R" -t "oraclebed ro" 2>&1) && ok "gh repo deploy-key add (read-only)" \
  || bad "gh repo deploy-key add (read-only)" "$out"
out=$(gh repo deploy-key add "$W/rw.pub" -R "$R" -t "oraclebed rw" -w 2>&1) && ok "gh repo deploy-key add -w" \
  || bad "gh repo deploy-key add -w" "$out"
out=$(gh repo deploy-key list -R "$R" 2>&1)
{ grep -q "oraclebed ro" <<<"$out" && grep -q "oraclebed rw" <<<"$out"; } && ok "gh repo deploy-key list" \
  || bad "gh repo deploy-key list" "$out"
# The same key again is GHES's 422 "key is already in use".
out=$(gh api "repos/$R/keys" -f title=again -f key="$(cat "$W/ro.pub")" 2>&1) \
  && bad "the same key twice is refused" "$out" || { grep -q "already in use" <<<"$out" && ok "the same key twice is refused" \
  || bad "the same key twice is refused" "$out"; }

# commit_in <dir> <file>: one new commit in the clone <dir>, whose sha it prints.
commit_in() { git -C "$1" -c user.name=ob -c user.email=ob@oraclebed.test commit -q --allow-empty -m "$2" && git -C "$1" rev-parse HEAD; }
out=$(git_as ro clone -q "$(url "$R")" "$W/c-ro") && ok "clone over SSH, read-only key" \
  || bad "clone over SSH, read-only key" "$out"
if [ -d "$W/c-ro/.git" ]; then
  commit_in "$W/c-ro" ro >/dev/null
  out=$(git_as ro -C "$W/c-ro" push -q "$(url "$R")" HEAD:refs/heads/ssh-ro) && bad "read-only key's push is refused" "$out" \
    || { grep -q "denied\|403\|Permission" <<<"$out" && ok "read-only key's push is refused" \
    || bad "read-only key's push is refused (no access error)" "$out"; }
fi
out=$(git_as rw clone -q "$(url "$R")" "$W/c-rw") && ok "clone over SSH, write key" || bad "clone over SSH, write key" "$out"
if [ -d "$W/c-rw/.git" ]; then
  head=$(commit_in "$W/c-rw" rw)
  out=$(git_as rw -C "$W/c-rw" push -q "$(url "$R")" HEAD:refs/heads/ssh-rw) && ok "write key's push" || bad "write key's push" "$out"
  got=$(gh api "repos/$R/git/ref/heads/ssh-rw" -q .object.sha 2>&1)
  [ "$got" = "$head" ] && ok "the push's ref over REST" || bad "the push's ref over REST" "want $head, got $got"
  out=$(git_as rw -C "$W/c-rw" push -q "$(url "$OTHER")" HEAD:refs/heads/ssh-rw) && bad "write key's push to $OTHER is refused" "$out" \
    || ok "write key's push to $OTHER is refused"
fi
# Protocol v0 over SSH (G32): a clone; then a fetch of a commit the write key pushes after it, from a clone holding 40
# commits the edge lacks, so the fetch negotiates over rounds of haves; and a shallow clone.
out=$(git_as ro -c protocol.version=0 clone -q "$(url "$R")" "$W/c-v0") && ok "v0 clone over SSH" || bad "v0 clone over SSH" "$out"
if [ -d "$W/c-v0/.git" ] && [ -d "$W/c-rw/.git" ]; then
  for i in $(seq 40); do commit_in "$W/c-v0" "local $i" >/dev/null; done
  v0head=$(commit_in "$W/c-rw" v0)
  git_as rw -C "$W/c-rw" push -q "$(url "$R")" HEAD:refs/heads/ssh-v0 >/dev/null
  out=$(git_as ro -C "$W/c-v0" -c protocol.version=0 fetch "$(url "$R")" refs/heads/ssh-v0:refs/remotes/v0/ssh-v0)
  got=$(git -C "$W/c-v0" rev-parse -q --verify refs/remotes/v0/ssh-v0)
  [ "$got" = "$v0head" ] && git -C "$W/c-v0" fsck >/dev/null 2>&1 \
    && ok "v0 fetch over SSH, 40 haves the edge lacks" || bad "v0 fetch over SSH, 40 haves the edge lacks" "want $v0head, got $got: $out"
fi
out=$(git_as ro -c protocol.version=0 clone -q --depth 1 "$(url "$R")" "$W/c-v0s") \
  && [ "$(git -C "$W/c-v0s" rev-list --count HEAD)" = 1 ] && ok "v0 shallow clone over SSH" || bad "v0 shallow clone over SSH" "$out"
# A deploy key reads only its own repository: another private one is not found (a public one reads as anonymous).
gh api user/repos -f name=ssh-private -F private=true >/dev/null 2>&1
out=$(git_as rw ls-remote "$(url "${R%%/*}/ssh-private")") && bad "write key's read of a private ${R%%/*}/ssh-private" "$out" \
  || { grep -q "not found" <<<"$out" && ok "write key's read of a private ${R%%/*}/ssh-private is not found" \
  || bad "write key's read of a private ${R%%/*}/ssh-private" "$out"; }

id=$(gh api "repos/$R/keys" -q '.[] | select(.title == "oraclebed rw") | .id' 2>&1)
out=$(gh repo deploy-key delete "$id" -R "$R" 2>&1) && ok "gh repo deploy-key delete" || bad "gh repo deploy-key delete" "$out"
out=$(git_as rw ls-remote "$(url "$R")") && bad "a deleted key no longer authenticates" "$out" \
  || ok "a deleted key no longer authenticates"
out=$(git_as ro ls-remote "$(url "$R")") && ok "the other key still does" || bad "the other key still does" "$out"
echo "fails: $fails"
exit $((fails > 0))
