#!/usr/bin/env bash
# The OCI distribution-spec conformance suite (v1.1.1, `opencontainers/distribution-spec/conformance`) against
# registrybed's edge, as its DRIVE: seeds as drive.mjs does, then runs the suite's pull and push workflows as `rmona`
# with a `write:packages` token, and its content-discovery and content-management workflows for the record (the first
# cut leaves most of them out; `decisions/OPEN-QUESTIONS.md`, F336). Exits with the pull and push workflows' result.
#   DRIVE="bash tests/registrybed/conformance.sh" bash tests/registrybed/run.sh
# Needs Go; builds the suite under /tmp/distribution-spec.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); F=$1
src=/tmp/distribution-spec
[ -d "$src" ] || git clone -q --depth 1 --branch v1.1.1 https://github.com/opencontainers/distribution-spec.git "$src"
[ -x /tmp/conformance.test ] || (cd "$src/conformance" && go test -c -o /tmp/conformance.test) || exit 1
tok=$(mktemp); trap 'rm -f "$tok"' EXIT
SEED_ONLY=$tok node "$here/drive.mjs" "$F" || exit 1
run() {  # <report dir> <workflow env vars...>
  mkdir -p "$1"
  (cd "$1" && env OCI_ROOT_URL="$F" OCI_NAMESPACE=rmona/conformance OCI_CROSSMOUNT_NAMESPACE=rmona/other \
    OCI_USERNAME=rmona OCI_PASSWORD="$(cat "$tok")" OCI_HIDE_SKIPPED_WORKFLOWS=0 OCI_DEBUG=0 OCI_REPORT_DIR="$1" \
    OCI_DELETE_MANIFEST_BEFORE_BLOBS=1 "${@:2}" /tmp/conformance.test -test.v 2>&1 | tail -40)
}
out=${OUT:-/tmp/registryb-conformance}
run "$out/pull-push" OCI_TEST_PULL=1 OCI_TEST_PUSH=1 | tee "$out.pull-push.log"
r=${PIPESTATUS[0]}
grep -qE '^(--- )?FAIL|Ran [0-9]+ of [0-9]+ Specs.*FAIL' "$out.pull-push.log" && r=1
run "$out/discovery-management" OCI_TEST_CONTENT_DISCOVERY=1 OCI_TEST_CONTENT_MANAGEMENT=1 > "$out.other.log"
echo "discovery and management (not gated):"; grep -E 'Ran [0-9]+|Passed|Failed' "$out.other.log" | tail -3
exit $r
