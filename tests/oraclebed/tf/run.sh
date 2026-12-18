#!/usr/bin/env bash
# oraclebed's Terraform oracle (`../run.sh`): terraform with the integrations/github provider against the install's
# HTTPS host (`base_url`), on the existing repository: an issue label, an issue and a repository file (`main.tf`).
# apply, a second plan that must find no changes, and destroy. Prints `ok <step>` or `FAIL <step>` and exits 1 on any
# FAIL. The token reaches the provider only through GITHUB_TOKEN.
#   TERRAFORM=<bin> GITHUB_TOKEN=<pat> bash tests/oraclebed/tf/run.sh <host> <owner> <repo> <work dir>
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
HOST=$1 OWNER=$2 REPO=$3 D=$4
TF=${TERRAFORM:?set TERRAFORM to the terraform binary}
mkdir -p "$D" && cp "$here/main.tf" "$D/" && cd "$D" || exit 2
export TF_IN_AUTOMATION=1 CHECKPOINT_DISABLE=1 TF_VAR_base_url="https://$HOST/" TF_VAR_owner=$OWNER TF_VAR_repo=$REPO
fails=0
step() { local name=$1; shift; if "$@" >"$D/$name.out" 2>&1; then echo "ok $name"; else echo "FAIL $name: $(tail -5 "$D/$name.out" | tr '\n' ' ')"; fails=$((fails + 1)); fi; }
echo "client: $("$TF" version | head -1)"
step init "$TF" init -no-color -input=false
step apply "$TF" apply -no-color -auto-approve -input=false
"$TF" plan -no-color -input=false -detailed-exitcode >"$D/plan.out" 2>&1; rc=$?
[ $rc = 0 ] && echo "ok plan after apply: no changes" || { echo "FAIL plan after apply: exit $rc: $(grep -E 'will be|must be|Error' "$D/plan.out" | head -5 | tr '\n' ' ')"; fails=$((fails + 1)); }
step destroy "$TF" destroy -no-color -auto-approve -input=false
grep -h 'version' .terraform.lock.hcl 2>/dev/null | head -1 | sed 's/^/provider /'
echo "fails: $fails"
exit $((fails > 0))
