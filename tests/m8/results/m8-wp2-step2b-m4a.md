# M8-WP2 step 2b: graft-m4a's F302, R29 and F178 rerun

**R29 and F178 close, and F302 needs a FRAME ruling: a cold write on a new isolate takes 3.3 s at the client at the
median and 8.1 s at p90, against a 2 s line, even with both data-center guesses.** No write had to retry its connect,
and no guess missed. Each cold write spends its time in two member reads that run side by side, the token's `auth`
and the repository's `resolve`, each 1.2 to 2.2 s on a group idle for 300 s. A warm isolate is only a little faster:
2.1 to 2.9 s at the client. The isolate is not the cost; the idle groups are.

Step 2b ran on 2026-12-18 from 19:30 to 20:33Z under the lead's GO, with a $1 stop. It ran as one self-tearing chain,
`S2_TAG=step2b STEPS='...' bash tests/m8/wp2/step2.sh chain`, with the `cold10`, `r29b` and `f178b` lines of
`tests/m8/wp2/step2.mjs`, from main `041fac492`. It cost **$0.42** on the graft-m4a prefix ($2.88 for the UTC day). It
made no Terraform or zone call and signed no `Release` entry. Raw output is in `tests/m8/raw/step2b/`.

## What ran

| Step | Result |
| --- | --- |
| Site day from main `041fac492` (F374's Identity 20.13 is new since step 2's site day), test-faults, INSIGHTS on, the live shard image `99adde9a…` | Sites a, b, c at 19:31 to 19:32Z (`4d6acc69`, `4db54407`, `9b5d4dac`). Wrangler lost one fetch on site a's queue step after its upload, so the step exited 1 and the chain tore down (nothing was running). Read back: site a's flags equal to before, crons `[]` on all three, each prsync queue's consumer on its site. The chain went on from `f161` with no second site day (`marks.log`) |
| Edge day from `041fac492`, test-faults, the live `FORMATS_ENABLED` | 19:36 to 19:37Z; every plain var equal before and after |
| The rows below | Every line's verdict PASS; no wasm trap (`traps.log`) |
| Clean, teardown | The row's repositories deleted; `teardown.py --sweep --shardkill`: no shard container running |

## F302: ten cold writes

Ten comments on one issue, each after 300 s with no request, from an orb in LAX. Each write is one curl with no
retry of its own; a failed connect would have been tried once more and the write left out. **None was left out:**
every write connected on its first try, with connect plus TLS done in 68 to 339 ms. An isolate is `new` when its
`x-graft-rate-isolate` had not been seen before. `/_bed/terminate` before each odd write did not decide this: write 2
got a new isolate with no terminate, and write 5 an old one after it, so the writes are grouped by the header.

| Write | Isolate | Connect / TLS ms | `auth` | `resolve` | `tier` | Edge `total` | Client ms |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | new | 85 / 144 | 1,301 | 1,478 | 107 | 2,537 | 2,973 |
| 2 | new | 98 / 152 | 1,614 | 1,878 | 97 | 2,568 | 3,069 |
| 3 | new | 109 / 159 | 1,503 | 1,957 | 679 | 3,108 | 3,608 |
| 4 | new | 80 / 130 | 1,240 | 1,468 | 455 | 2,671 | 3,175 |
| 5 | warm (4's) | 106 / 167 | 1,400 | 956 | 614 | 2,597 | 2,866 |
| 6 | new | 83 / 130 | 2,005 | 2,219 | 106 | 3,073 | 3,598 |
| 7 | warm (6's) | 51 / 100 | 996 | 1,067 | 78 | 1,886 | 2,130 |
| 8 | warm (6's) | 272 / 333 | 1,017 | 1,068 | 505 | 1,995 | 2,408 |
| 9 | new | 292 / 339 | 1,601 | 6,591 | 463 | 7,567 | 8,102 |
| 10 | new | 39 / 68 | 1,636 | 1,894 | 620 | 3,005 | 3,313 |

- **New isolate, 7 writes:** client median **3,313 ms**, p90 **8,102 ms** (nearest rank; the next is 3,608). Edge
  `total` median 3,005 ms.
- **Warm isolate, 3 writes:** client 2,130, 2,408 and 2,866 ms; edge 1,886, 1,995 and 2,597 ms.
- **Excluded:** none. No write retried its connect.
- **Guesses:** every new isolate took both guesses from the data center (`resolve_guess` and `token_guess` 2), every
  warm one its own (1), and none missed (`resolve_guess_miss` and `token_guess_miss` absent on all ten).

`auth` reads the token's row and `resolve` the repository's, side by side, so the slower one sets the write. On a new
isolate each took 1.2 to 2.2 s; on a warm one about 1.0 s each. A warm isolate has the rows cached but still reads
through groups idle for 300 s, whose spread passes meet followers first (step 2, F162's reads). Write 9's `resolve`
took 6.6 s, a single outlier this run does not explain. The guess build (option (1), `colo-resolve`) works as
designed, and the line is still missed by about 1.3 s at the median: what is left is member round trips on idle
groups, which no edge-side option removes.

## R29: closed

A scratch repository (repo:65680) was created and deleted, its leader (site 0) aborted at 20:29:06Z, then nothing
reached the group for 60 s: no `/status`, no read, no `/campaign`. The early purge was the group's first request
since the abort, and it answered **200 on its first call** after 25.7 s: three members retired, 19 objects, no 409.
Site a's one `/campaign` in the row's window (20:28:55Z) came before the delete, from the create. From the abort to
the purge's answer, no site logged a `/campaign` or `/suspect`. The `/elections` rows could not be read after: the
purged members answer "member not joined". That the group was leaderless at the purge is an inference: the leader
was aborted and nothing could elect another until a request came (step 2, F162).

## F178: closed for the manifest and entry reads

One clone filled the clone cache (`miss`), and the next read it (`hit`). Then a clone with each
`x-graft-cache-fail` and the bed token:

| Fault | Upload-pack answers | `x-graft-clone-cache` | Edge log |
| --- | --- | --- | --- |
| `manifest` | 200, 200 | miss (the shard answered) | `{"cacheRead": "manifest", "repo": 65679, "why": "clone/65679/…/manifest: get: … (10001) (x-graft-cache-fail manifest)"}` |
| `entry` | 200, 200 | miss (the shard answered) | `{"cacheRead": "entry", …, "why": "clone/65679/…/0: get: … (10001) (x-graft-cache-fail entry)"}` |
| `chain` | 200, 200 | hit | none: this repository's entry is whole, with no composed manifest, so no chain read ran |
| none, after | 200, 200 | hit | none |

No 500 and no `fivexx` line. The chain read's fault runs only for a composed manifest, which a small repository does
not get; that path is `ChainCheck::Late`'s 503 `Retry-After: 1`, covered natively by
`a_failed_clone_cache_read_is_a_miss_or_late_never_an_error`.
