# Cloudflare's clock for the WP7 drivers, sourced by m7t.sh, m7b.sh and f309.sh. A restore's cutoff is compared with
# the times Cloudflare stamps on committed rows, so a step that waits for a cutoff must wait on Cloudflare's clock: on
# 2026-12-07 graft-m7f's orb ran 65 s ahead (unsynchronized), its cutoff step waited on the orb clock, and set B landed
# before the cutoff by Cloudflare's time and was restored (`tests/m7/results/f309-window-plan.md`, "The 2026-12-07
# starts").
# cf_now: Cloudflare's time in epoch seconds, from the API's Date header. Prints nothing and fails when the header
# cannot be read; callers fail too, never falling back to the orb clock.
cf_now() {
  local d
  d=$(curl -s -m 20 -o /dev/null -D - https://api.cloudflare.com/client/v4/ | tr -d '\r' | sed -n 's/^[Dd]ate: //p' | head -1)
  [ -n "$d" ] && date -u -d "$d" +%s
}
# cf_cutoff: the next whole Cloudflare minute into $L/cutoff, marked with both clocks and the skew, then a wait until
# Cloudflare's time is at least the cutoff plus CUTOFF_MARGIN (5 s). Fails if Cloudflare's Date is unreadable.
cf_cutoff() {
  local n o c t
  n=$(cf_now) || { mark "cutoff: Cloudflare's Date header unreadable; no cutoff"; return 1; }
  o=$(date +%s); c=$(( (n / 60 + 1) * 60 ))
  date -u -d "@$c" +%FT%TZ >"$L/cutoff"
  mark "cutoff $(cat "$L/cutoff") (Cloudflare $(date -u -d "@$n" +%TZ), orb $(date -u -d "@$o" +%TZ), orb ahead by $(( o - n )) s)"
  while :; do
    t=$(cf_now) || { mark "cutoff: Cloudflare's Date header unreadable while waiting"; return 1; }
    [ "$t" -ge $(( c + ${CUTOFF_MARGIN:-5} )) ] && break
    sleep 2
  done
  mark "cutoff passed: Cloudflare $(date -u -d "@$t" +%TZ), orb $(date -u +%TZ)"
}
