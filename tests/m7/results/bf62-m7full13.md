# BF-62 on graft-m7full13: a front script's deploy failed once, so nothing ran

graft-m7full13 (2026-12-15, main `443684f4`, STOP $160) stopped in `siteday` at 21:41:58Z. All three sites were added on
their first tries and the site scripts deployed. Wrangler then uploaded `graft-m7full13-site-a-front`, and the
Cloudflare API answered "This Worker does not exist on your account" (code 10007) for the same script, the error
graft-m7full10's hook sink got. The fronts' deploy, the site day and both edge deploys still ran outside `twice`. The
chain tore down with an empty read-back at 21:45:51Z, $0 at the last read before teardown.

| Step | Orb clock |
| --- | --- |
| Chain start | 21:27:45Z |
| `sites`: a, b and c on try 1 | 21:38:45Z to 21:40:12Z |
| `siteday`: site a front deploy 10007; exit 1 | 21:41:58Z |
| Teardown done, empty read-back | 21:45:51Z |

The site day, the fronts' deploy and both edge deploys now run under `twice` (`5b3b3a90`). Before genesis a second
site day changes nothing that ran (`tests/m7/wp7/m7b.sh`, `site_day`). graft-m7full14 runs on it.
