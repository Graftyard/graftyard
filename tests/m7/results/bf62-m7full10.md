# BF-62 on graft-m7full10: the hook sink's deploy failed once, so nothing ran

graft-m7full10 (2026-12-15, main `4389d7e4`, STOP $160) passed `install`'s edge check on its first try, then stopped in
`tools` at 18:03:01Z. Wrangler uploaded the hook sink (`graft-m7full10-hooksink`), and the Cloudflare API then
answered "This Worker does not exist on your account" (code 10007) for the same script. That deploy was the one deploy
in `run7.sh` not under `twice`. The chain tore down with an empty read-back at 18:07:53Z, $0 at the last read before
teardown.

| Step | Orb clock |
| --- | --- |
| Chain start | 17:55:11Z |
| `install`: edgecheck passed on try 1 | 18:01:16Z |
| `tools`: hook sink deploy 10007; exit 1 | 18:03:01Z |
| Teardown done, empty read-back | 18:07:53Z |

The hook sink's deploy now runs under `twice`, as every other deploy in the chain does (`b9c6bc22`).
graft-m7full11 runs on it.
