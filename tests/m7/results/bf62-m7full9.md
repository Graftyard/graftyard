# BF-62 on graft-m7full9: `install`'s edge check got no answer, so nothing ran

graft-m7full9 (2026-12-15, main `5a9ecc2f`, STOP $160, the first row with `start-retry`) stopped in `install` at
17:46:39Z, before the genesis. The edge check (`run7.sh` `edgecheck`, `/_bed/commit_shed`) got no matching answer on
its three tries, 10 s apart, right after `install`'s `secret put BED_TOKEN` made a new edge version. The edge's Workers
Logs hold none of those requests, and the check kept no status, so what answered is not known. The chain tore down
with an empty read-back at 17:51:05Z, $0 at the last read before teardown.

| Step | Orb clock |
| --- | --- |
| Chain start | 17:39:12Z |
| Site day | 17:43:45Z |
| Genesis signed, edge deployed | 17:45:17Z |
| `install`: edgecheck failed three times; exit 1 | 17:46:39Z |
| Teardown done, empty read-back | 17:51:05Z |

The same check passed on graft-m7full5 to graft-m7full8, and no edge code changed between graft-m7full8's main and
this one. `edgecheck` now tries nine times, 20 s apart, and logs each failed answer's status and body (`4389d7e4`).
graft-m7full10 runs on it.
