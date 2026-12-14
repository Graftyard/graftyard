#!/usr/bin/env bash
# BF-62's full row's pollers, as their own orb service beside the chain (`tests/m7/results/f334-front-plan.md`, "The
# next row: plan and cost"): entrypoll (every 10 s), abpoll (defaults only: KNOB=off) and evidencepoll (every 5 s), each
# from the chain's `before` or `load` mark, so placement and leader lag are kept from before the load, to the `down`
# mark. Their lines go to $HOME/.cache/<prefix without graft->/polls/. The rolling guard is not here: it runs in the
# chain's `load` step (`drive.mjs`).
#   amp orb service start <name>poll --command 'cd <repo> && P=<prefix> bash tests/m7/wp4/polls.sh'
set -a; . "$HOME/.env"; set +a
: "${P:?P, the prefix of the row, is required}"
export P M7W4=$HOME/.$P START='before|load'
# IPv4 first, as run7.sh sets for the chain: the orb cannot route a Worker's IPv6 addresses (graft-m7full3).
case " ${NODE_OPTIONS:-} " in *" --dns-result-order=ipv4first "*) ;; *) export NODE_OPTIONS="${NODE_OPTIONS:+$NODE_OPTIONS }--dns-result-order=ipv4first" ;; esac
export GRAFT_EDGE=https://$P-edge.$CF_WORKERS_SUBDOMAIN.workers.dev GRAFT_TOOLS_EDGE=https://$P-tools-edge.$CF_WORKERS_SUBDOMAIN.workers.dev
O=$HOME/.cache/${P#graft-}/polls; mkdir -p "$O"
EVERY=10000 node tests/m7/wp4/entrypoll.mjs "$O/entry.jsonl" >"$O/entrypoll.log" 2>&1 &
KNOB=off node tests/m7/wp4/abpoll.mjs "$O/abpoll.jsonl" >"$O/abpoll.log" 2>&1 &
EVERY=5000 node tests/m7/wp4/evidencepoll.mjs "$O/evidence.jsonl" >"$O/evidencepoll.log" 2>&1 &
wait
# The supervisor restarts a service whatever its exit; stop this one once the row is down.
[ -n "${SERVICE:-}" ] && sudo -n systemctl stop --no-block "amp-svc-$SERVICE.service"
exit 0
