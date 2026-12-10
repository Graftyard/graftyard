# A hosted row's teardown on any end, sourced by a row script that defines `teardown` (and optionally `stop_children`)
# and, once its variables are set, calls `teardown_mode` and then `teardown_on_exit "$0" VAR...`.
#
# `amp orb service stop` sends TERM to the service's whole control group and SIGKILLs what is left 90 s later
# (`TimeoutStopSec`), and the service's own exit kills the group too, so a teardown run inline from an EXIT trap dies
# there: vault8's was cut after two steps. So on EXIT, INT or TERM the row claims the teardown ($W/teardown.lock) and
# hands it to a transient systemd unit of its own (`sudo -n systemd-run`), outside the service's group, and exits. The
# unit runs the script again with ROW_TEARDOWN=1 and the named variables, and `teardown_mode` runs `teardown` alone,
# ignoring INT and TERM. Without a systemd service or `sudo -n`, or with ROW_TEARDOWN_INLINE=1, the teardown runs
# inline, still ignoring INT and TERM. The lock is taken before the hand-off, so a service restart sees it at once
# (`teardown_started`) and starts no second row. Drilled by tests/m7/wp15/teardown-drill.sh.

# teardown_on_exit SCRIPT VAR...: arms the hand-off. Each VAR that is set goes to the unit beside HOME and PATH.
teardown_on_exit() {
  _TD_SCRIPT=$(readlink -f "$1"); shift
  _TD_VARS=("$@")
  trap _td_handoff EXIT
  trap '_td_say "signal"; exit 3' INT TERM
}

_td_say() { if declare -F say >/dev/null; then say "$*"; else echo "$(date -u +%FT%TZ) $*"; fi; }

_td_handoff() {
  trap '' INT TERM; trap - EXIT
  declare -F stop_children >/dev/null && stop_children
  mkdir "${W:?}/teardown.lock" 2>/dev/null || { _td_say "teardown already claimed"; exit; }
  if [ -z "${ROW_TEARDOWN_INLINE:-}" ] && [ -n "${INVOCATION_ID:-}" ] && sudo -n true 2>/dev/null; then
    local unit args=(-E "HOME=$HOME" -E "PATH=$PATH" -E ROW_TEARDOWN=1) v
    unit="row-teardown-${RUN:-row}-$(date +%s)"
    for v in "${_TD_VARS[@]}"; do [ -n "${!v+x}" ] && args+=(-E "$v=${!v}"); done
    if sudo -n systemd-run --quiet --collect --unit="$unit" --uid="$(id -u)" --gid="$(id -g)" \
        --working-directory="$PWD" "${args[@]}" /bin/bash "$_TD_SCRIPT"; then
      _td_say "teardown handed to $unit"
      exit
    fi
    _td_say "systemd-run failed: the teardown runs inline"
  fi
  teardown
}

# In the row script, after its variables are set: in the hand-off's unit, runs the teardown and exits.
teardown_mode() {
  [ -n "${ROW_TEARDOWN:-}" ] || return 0
  trap '' INT TERM
  teardown
  exit 0
}

# True once a teardown was claimed for the row in $W.
teardown_started() { [ -e "${W:?}/teardown.lock" ]; }
