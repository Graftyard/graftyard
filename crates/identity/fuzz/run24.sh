#!/usr/bin/env bash
# LR-3's fuzz run (`build/BUILD-PLAN.md`, M8-WP3): every target in this directory for 24 hours of its own time, all at
# once, one libFuzzer worker each at nice 19 so the beds still get CPU. Each target runs in one-hour slices and logs a
# line to `$D/<target>/slices` after each, so a restart of the orb or of this script resumes from the target's corpus
# and keeps the hours already done. Crashes go to `$D/<target>/artifacts/`, and a target with one stops there.
#   bash run24.sh            # D defaults to ~/fuzz-lr3
set -u
here=$(cd "$(dirname "$0")" && pwd)
D=${D:-$HOME/fuzz-lr3}
SLICE=${SLICE:-3600}
HOURS=${HOURS:-24}
bin="$here/target/x86_64-unknown-linux-gnu/release"
targets=(saml_response ldap_reply webauthn ghs_token gpg_key oidc_id_token)
seeds() {
  case $1 in
  saml_response) echo "$here/../tests/saml" ;;
  *) echo "$here/seeds/$1" ;;
  esac
}
one() {
  local t=$1 dir="$D/$1"
  mkdir -p "$dir/corpus" "$dir/artifacts"
  touch "$dir/slices"
  while [ "$(wc -l <"$dir/slices")" -lt "$HOURS" ]; do
    if [ -n "$(ls -A "$dir/artifacts")" ]; then
      echo "$t: stopped on a finding in $dir/artifacts" >>"$dir/slices.note"
      return
    fi
    local start=$(date -u +%s)
    nice -n 19 "$bin/$t" -max_total_time="$SLICE" -print_final_stats=1 -artifact_prefix="$dir/artifacts/" \
      "$dir/corpus" "$(seeds "$t")" >"$dir/last.log" 2>&1
    local code=$? end=$(date -u +%s)
    local stats=$(grep -E '^#[0-9]+' "$dir/last.log" | tail -1)
    cat "$dir/last.log" >>"$dir/all.log"
    # A slice counts only when it ran its whole length; a killed one is redone from the corpus it grew.
    if [ $((end - start)) -ge $((SLICE - 5)) ]; then
      echo "$(date -u +%FT%TZ) exit=$code secs=$((end - start)) $stats" >>"$dir/slices"
    else
      echo "$(date -u +%FT%TZ) short exit=$code secs=$((end - start)) $stats" >>"$dir/short"
      [ $code -ne 0 ] && sleep 5
    fi
  done
}
for t in "${targets[@]}"; do one "$t" & done
wait
