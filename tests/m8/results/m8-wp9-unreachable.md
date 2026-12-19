# M8-WP9: graft-m3f's unreachable repositories traced (F331, F355, F357, F358)

Read-only, 2026-12-19 07:55 to 08:15Z, at $0. No write, site day, edge day or repair. Reads: member `/status` and `/read` and each site's registry row through graft-m3f's tools edge (`/census`, `/member`, `/registry`); REST and git reads through the m3f and m2b edges; Workers Logs; R2 listings of graft-m2b's three pack buckets; the records.

None of the four is a product bug. F331, F357 and F358 are state that the test harness's retire left behind, and the product's delete and purge cannot create it. F355's refusals are fixed on graft-m2b by `gc-covered-promotion`. That fix was deployed in m2b's 2026-12-19 site day from `3efba143c`, which contains it.

## F331 is F357 and F358 on one repository

`m3-member/ssh-m3fcut` (`repo:3932162`) still answers 503 after 23 s: "the repository's tier rows did not answer; retry (repo:3932162: repo:3932162#2#f1: 409)".

| Fact | Read |
| --- | --- |
| The owner's `Authz` still lists the name | `authz:7100002` `{"repo": "ssh-m3fcut"}` answers `{"live": true, "repo": 3932162}` |
| Every member is not joined | `/status` of `#1#f0`, `#1#f1`, `#1#f2`, `#2#f0`, `#2#f1`, `#2#f2`: `{"joined": false, "retired": null}`; `/read` answers 409 "member not joined" |
| Site 1's registry row names a re-placement's member | rows: site 0 `#1#f0`, site 1 `#2#f1` (generation 2), site 2 `#1#f2` |
| No member carries the `retired` row | `retired: null` on all six |

The harness retired and purged this repository on 2026-11-20 as M6-WP2's cleanup (`tests/m6/results/m6-wp2.md`, "Cleanup": `retirenets.mjs`, then `purge.py`). It wrote no `DeleteRepo`, which is F357's link. It left the generation-2 registry row, which is F358's link: the lookup reaches `#2#f1` at `Step::Registry`, takes its 409 as `Skip` rather than "not joined", and runs out its time, so the edge answers 503 instead of `retired-gone`'s 404. The retire ran before `retire-sticks` deployed, so no member carries the row. `tests/fanout/reretire/graft-m3f.txt` does not list 3932162, so it was never re-retired.

This repository is one step worse than the F358 rows. If its registry rows were deleted, the lookup would end at three bootstrap 409s, and `first_use` would build an empty group for a repository its owner still lists, because no member refuses `/join`. That is the graft-m1 revive in `decisions/DECISIONS.md`, "`retire-sticks`".

`m3-member/bf46-ssh` answers 200 in 2 s.

## F357 and F358 are unchanged since 2026-12-11

`m3org/j4` (`repo:65536`) answers 404 in 5 s. `authz:7100001` still names it `{"live": true, "repo": 65536}`. Its members carry `retired` (`#1#f0` at 1795498863883), and its registry rows name only generation 1.

`m3org/am2-l015` (`repo:65630`) answers 503 after 20 s, naming `repo:65630#2#f1: 409`. Its rows are site 0 `#1#f0`, site 1 `#2#f1` and site 2 `#1#f2`, and its members carry `retired`. `repo:65619` has the same rows.

`repo:65612` has a site-1 row naming `#3#f1` (retired). `#2#f1` is still joined: a follower in term 1 with no config, applied 0 and no `retired` row, as F358 recorded.

## Product exposure: none of F331, F357 or F358

The product path deletes first and unregisters as it purges:

- `DELETE /repos/{owner}/{repo}` commits `DeleteRepo` on the owner's `Authz` (`workers/edge/src/repos.rs`).
- The admin purge refuses unless the name is `Deleted` (`workers/edge/src/purge.rs`, `purge::gate`).
- The purge sends `/purge_retire`, which writes the `retired` row, and deletes each site's registry row naming that member (`unregister`).

The harness's `/retire` is a test-faults route, and `retirenets.mjs` does none of the three. The lookup rule that a registry member's 409 is no evidence of "no group" stays as built (`a_minority_join_with_no_config_reads_as_no_group`): no product path leaves a registry row on a retired member.

## F355: the refusals are gone; the empty refs did not recur

| Repository | 2026-12-11 | 2026-12-19, read here |
| --- | --- | --- |
| `m2b/bf87f` (`repo:65565`) | `info/refs` refused: `pack/65565/01M9GPNW….pack`: no bucket holds a copy | v0 `info/refs` 200 with `main` and `big-vault9`; v2 `ls-remote` lists both; `git fetch main` rc 0, 32 commits, connectivity check clean |
| `m2b/bf87g` (`repo:65566`) | 503 on every `git-upload-pack`, the same refusal for `01M9HEWP…` | v0 200 with `main` and `big-vault10`; fetch rc 0, 33 commits, clean |
| `m2b/bf87h` (`repo:65567`) | `info/refs` 200 with no refs (`capabilities^{}` only) | v0 200 with `main` and `big-vault11`; fetch rc 0, 32 commits, clean |

None of the three buckets still holds a pack under `pack/65566/01M9HEWP` or `pack/65565/01M9GPNW` (listings at 08:10Z). Every disk was cold, so each read rehydrated from the packs the set keeps and not from the deleted pack. Site a's Workers Logs record one `shard rehydrate` per network, at 07:57:46Z, 07:57:55Z and 07:58:04Z:

- `repo:65565` loaded 342 entries, 5 markers, 4 packs (226.6 MB) and 2 refs, with one promotion `skipped`.
- `repo:65566` loaded 336 entries, 5 markers, 4 packs and 2 refs, with one promotion `skipped`.
- `repo:65567` loaded 338 entries, 10 markers, 4 packs and 2 refs, with one promotion `skipped`.

Seven days of logs hold no "no bucket holds a copy matching" line on any install. The `skipped: 1` is `GcRead::covers` leaving out the last promotion a kept run covers, which is `gc-covered-promotion`'s rule, working on a hosted install. So the refusal's cause, traced natively on 2026-12-11, is confirmed fixed on m2b.

**Product exposure of the refusal:** before the fix, any repository whose last promotion was more than `RUNS_KEPT` × `consumed_keep_ms` (28 days by default) older than its newest GC run. The fix reached m2b on 2026-12-19 and m3f on 2026-12-11. A production install ships with it.

**65567's empty refs is not explained.** On 2026-12-19 the same v0 read answers both refs. Workers Logs end about 2026-12-12, so nothing from 2026-12-11 11:55Z can be read, and the shard's disk from then is gone. It is no product finding on this evidence, and nothing read-only can settle it now. A repeat would show as a v0 advertisement of `capabilities^{}` only on a repository whose leader's refs read lists refs.
