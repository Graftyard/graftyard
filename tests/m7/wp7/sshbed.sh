#!/usr/bin/env bash
# $0, local: every git and ssh line f309.sh's window runs (w1 to w3, the probe of window-pre and window-post, and the
# control), run for real with this machine's git and OpenSSH, against a throwaway sshd on 127.0.0.1:$PORT. The drills
# stub these lines (GIT_CLONE, PROBE_KEYSCAN), and graft-m7f's eighth window (2026-12-08) stopped at w1 on
# `fsck --strict -q`, which git 2.56 refuses. `sshc` and `clone` are sourced from f309.sh itself, with HOST pointed
# here; w1's fsck block is run from f309.sh's own lines too. Needs sudo for sshd and a throwaway account, f309git,
# removed on exit. Prints PASS or FAIL per line; exits 1 on any FAIL.
#   bash tests/m7/wp7/sshbed.sh
set -u
PORT=${PORT:-2299}; A=$(mktemp -d); trap 'echo; sudo tail -3 $A/sshd.log; sudo userdel f309git 2>/dev/null; sudo kill $(cat $A/sshd.pid 2>/dev/null) 2>/dev/null; sudo rm -rf $A' EXIT
F=$(cd "$(dirname "$0")" && pwd)/f309.sh
ok=0; pass() { echo "PASS $*"; }; fail() { echo "FAIL $*"; ok=1; }
# A git account: authorized keep key only; a bare repo with one commit at git@HOST:m7ra/own.git.
sudo useradd -M -d $A/srv -s /bin/sh f309git 2>/dev/null; sudo usermod -p '*' f309git
sudo mkdir -p $A/srv/.ssh $A/srv/m7ra
ssh-keygen -q -t ed25519 -N "" -f $A/keep.key; ssh-keygen -q -t ed25519 -N "" -f $A/late.key
sudo cp $A/keep.key.pub $A/srv/.ssh/authorized_keys
git init -q $A/src; echo a >$A/src/a1.txt; git -C $A/src add a1.txt
git -C $A/src -c user.name=d -c user.email=d@example.invalid commit -q -m a; head=$(git -C $A/src rev-parse HEAD)
sudo git clone -q --bare $A/src $A/srv/m7ra/own.git
sudo chmod -R a+rX $A/srv
sudo ssh-keygen -q -t ed25519 -N "" -f $A/hostkey
# The git account's forced command: git-upload-pack of the requested repository under $A/srv, as graft-m3f's sshd
# serves git@host:owner/repo.git.
cat >$A/serve.sh <<EOF2
r=\$(echo "\$SSH_ORIGINAL_COMMAND" | sed -n "s/^git-upload-pack '\\(.*\\)'\$/\\1/p")
exec git-upload-pack "$A/srv/\$r"
EOF2
chmod a+rx $A $A/serve.sh
cat >$A/sshd_config <<EOF
Port $PORT
ListenAddress 127.0.0.1
HostKey $A/hostkey
PidFile $A/sshd.pid
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
AuthorizedKeysFile $A/srv/.ssh/authorized_keys
AllowUsers f309git
StrictModes no
UsePAM no
Match User f309git
  ForceCommand /bin/sh $A/serve.sh
EOF
sudo /usr/sbin/sshd -t -f $A/sshd_config || { echo "sshd config refused"; exit 2; }; sudo /usr/sbin/sshd -f $A/sshd_config -E $A/sshd.log || { echo "sshd did not start"; exit 2; }
sleep 1
# f309.sh's helpers, as the window sources them.
L=$A/L; mkdir -p $L; HOST=127.0.0.1; unset GIT_CLONE PROBE_KEYSCAN PROBE_HTTP
eval "$(sed -n '/^sshc() {/,/^}/p;/^clone() {/,/^}/p' $F)"
# git@HOST in the URL as f309.sh writes it; -o User maps it to the throwaway account (the orb's own `git` is locked).
SSH_DIAL="-p $PORT -o User=f309git"; export SSH_DIAL
# Clone URLs are git@HOST:repo.git: the orb's git account (shell git-shell), authorized and forced to upload-pack
# under $A/srv by this sshd only.
# git@HOST in the URL as f309.sh writes it; -o User maps it to the throwaway account (the orb's own `git` is locked).
SSH_DIAL="-p $PORT -o User=f309git"
# probe's keyscan and fingerprint (window-pre/post): ssh-keyscan -T 15 -t ed25519 HOST; ssh-keygen -lf.
w=$A/w; mkdir -p $w
ssh-keyscan -T 15 -t ed25519 -p $PORT "$HOST" 2>/dev/null >"$w/k"; fp=$(ssh-keygen -lf "$w/k" 2>/dev/null | awk '{print $2}')
want=$(ssh-keygen -lf $A/hostkey.pub | awk '{print $2}')
[ -n "$fp" ] && [ "$fp" = "$want" ] && pass "keyscan + ssh-keygen -lf: $fp" || fail "keyscan fp '$fp' want $want"
# known_hosts from keyscan with a port is written as [host]:port, which StrictHostKeyChecking reads as is.
cp "$w/k" "$L/known"
# w1: clone with the keep key, rev-parse, fsck --strict (the fixed line), and the old -q line for the record.
out=$(clone $A/keep.key m7ra/own $w/k1); rc=$?
[ $rc = 0 ] && pass "w1 clone (git clone -q over sshc): rc 0" || fail "w1 clone rc $rc: $out"
got=$(git -C $w/k1 rev-parse HEAD 2>/dev/null)
[ "$got" = "$head" ] && pass "w1 rev-parse HEAD = $got" || fail "w1 rev-parse '$got' want $head"
# f309.sh's own w1 fsck block, with its log and mark.
out=$(w=$w/k1x; mkdir -p "$w"; cp -r $w/../k1 "$w/k"; log() { cat >>"$L/$1.log"; }; mark() { echo "MARK $*"; }; GIT_CLONE=
  eval "$(sed -n '/^  if \[ -z "\${GIT_CLONE:-}" \] || \[ -d "\$w\/k\/.git" \]; then/,/^  fi/p' "$F")"); rc=$?
[ $rc = 0 ] && echo "$out" | grep -q "w1: fsck --strict clean" && pass "w1 fsck block (f309.sh's lines): $out" || fail "w1 fsck block rc $rc: $out"
git -C $w/k1 fsck --strict -q >/dev/null 2>&1; rc=$?
echo "NOTE fsck --strict -q exits $rc here (129 on git 2.56: the eighth window's failure)"
# w2: the late key, refused: rc != 0 and "Permission denied (publickey)" in git's output.
out=$(clone $A/late.key m7ra/own $w/l); rc=$?
[ $rc != 0 ] && echo "$out" | grep -q "Permission denied (publickey)" && pass "w2 late key: rc $rc, Permission denied (publickey)" \
  || fail "w2 late key rc $rc: $(echo "$out" | tr '\n' ' ' | cut -c1-200)"
# probe's random key: the same refusal text.
ssh-keygen -q -t ed25519 -N "" -C "f309-random" -f "$w/r"
out=$(clone "$w/r" m7ra/own "$w/c"); rc=$?
[ $rc != 0 ] && echo "$out" | grep -q "Permission denied (publickey)" && pass "probe random key: refused" || fail "probe random key rc $rc: $out"
# w3: the keep key again, same head.
out=$(clone $A/keep.key m7ra/own $w/k2); rc=$?; got=$(git -C $w/k2 rev-parse HEAD 2>/dev/null)
[ $rc = 0 ] && [ "$got" = "$head" ] && pass "w3 clone + rev-parse = $got" || fail "w3 rc $rc head '$got'"
# A host key that is not the pinned one fails StrictHostKeyChecking (the control's and w1's guard against a wrong edge).
ssh-keygen -q -t ed25519 -N "" -f $A/other; echo "[127.0.0.1]:$PORT $(cut -d' ' -f1,2 $A/other.pub)" >"$L/known"
out=$(clone $A/keep.key m7ra/own $w/k3); rc=$?
[ $rc != 0 ] && echo "$out" | grep -qi "host key verification failed\|REMOTE HOST IDENTIFICATION" && pass "wrong pinned host key: refused (rc $rc)" \
  || fail "wrong host key rc $rc: $(echo "$out" | tr '\n' ' ' | cut -c1-200)"
exit $ok
