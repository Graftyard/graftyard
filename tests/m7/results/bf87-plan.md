# M7-WP15: BF-87 hosted (plan, 2026-12-08)

BF-87 (`build/BUILD-PLAN.md`, M7-WP15) measures F230 and F232 once on a test install with its vault: 100 objects that
arrived inline, force-pushed away, must leave every bucket's `archive/` path after the install's windows and the vault
a restore window after that, with every fold still rebuilt from genesis under the same digests. The code is on branch
`m7-wp15` (`decisions/DECISIONS.md`, "`inline-gc`" and "`vault-gc-runs`"), at $0 with native tests, plant370, plant371,
edgeboot, vaultbed, exportbed and restorebed. **Nothing below runs without the lead's GO.**

## Where

`graft-m2b` (three sites, enam, weur and apac), as BF-84 and F229 ran, with a new vault `graft-m2b-vault` on the vault
account (bucket and Worker, `graftyard vault init`), deleted at teardown. The runner account is not used.

## Every window shortened through the hook, never in wall time

No product constant changes. The test-faults site already records `GcEvent::Windows` on `/bench_seed` (`gcWindows`), and
every rule reads it: the cruft keep, which on a GC chain is now also the archive age (`View::gc_keep_ms`), `ref_log`,
`consumed_keep_ms` and the run cadence. The vault is built with `--features test-faults`, which alone takes a chain's
`Windows` for its keep, its probe interval and its delay past the install's deletion (`honours_windows`). The row sets:

| Window | Product | Row |
| --- | --- | --- |
| `cruft_keep_ms` (cruft, and the archive age on a GC chain) | 14 days | 10 min |
| `ref_log_keep_ms` (`RESTORE_WINDOW`, also the vault's delay) | 35 days | 10 min |
| `consumed_keep_ms` (`CONSUMED_KEEP`) | 7 days | 5 min |
| `every_ms` (run cadence) | 1 day | 2 min |

Two waits the hook does not reach:
- **The vault's bucket lock (35 days).** The vault's stripped copy is written a window after the install's 410, but the
  original `feed/` object it replaces stays locked for 35 days, so the delete is refused and retried daily. The row
  therefore measures the vault on what the hook shortens: the stripped copy under `stripped/` exists with the covered
  entries stripped, and the original is still listed beside it, its delete refused by the lock and tried again each
  pass (a GET, a refused put and a refused delete every 10 s, a few thousand Class A and B ops in the row). In a
  product vault this cannot happen: the strip comes `RESTORE_WINDOW` after the install's 410, which is after the
  object's own 35-day lock ran out. The
  original's removal 35 days on is the one clause left to a later read, named in the results file. A vault bucket
  created with a shorter lock would test a different product, so the row does not do that.
- **The sweeper's cadence** (`*/15`), which the row waits out as BF-84 did.

## Days

| Day | What changes |
| --- | --- |
| Image | None expected: no `containers/` change since F229's image; checked against `image.txt` before the day |
| Site 1 | This tree, `GRAFTYARD_GC=1`, `GRAFTYARD_ROLLUP=1`, `GRAFTYARD_GC_CHAINS=<row repo>`, and `GRAFTYARD_INLINE_GC=1` |
| Edge | This tree: the entries endpoint's stripped read (`restore_rows`) and `INLINE_GONE`. `FORMATS_ENABLED` unchanged (32.53 is already on) |
| Vault | `graftyard vault init` with the test-faults vault build, `stripped/` among the lock rules |
| Site off | Teardown: every GC and inline variable dropped |

`GRAFTYARD_INLINE_GC` goes on in the same site day as GC only because this is a test install whose edge day lands
before the first archive is due (10 minutes); on a real install the edge and vault days come first, as the decision says.

## The row

1. **Seed.** Repository `m2b/bf87` (one chain), `gcWindows` set, GC started. Push a branch carrying 100 objects in
   pushes under `INLINE_MAX`, so each arrives inline (`curl` to `/info/refs` shows the entries hold `PackRef::Inline`),
   then promote once so the tail is covered, and force-push the branch away.
2. **Archive.** Wait the 10-minute cruft keep: the leader archives the entries in format 2. Read back from the first two
   content buckets: the `archive/` object's header is v2, each inline pack is under `inline/{chain}/{index}-{slot}` in
   two buckets, and the entries endpoint answers the stored rows byte for byte (the vault's `entries/` comparison).
3. **Fold.** A fresh learner placed on the chain loads from genesis through the v2 archive; its core and metadata digests
   at the archive's `to` equal the leader's (`/_bed/identity` `ranges`).
4. **Collect.** The run after the force-push and `ref_log`'s 10 minutes covers the entries. After `consumed_keep_ms`, the
   sweeper deletes each `inline/` key; record each key's last-seen and first-gone time in every bucket (`watch.sh`), and
   check none goes before the run's keep.
5. **Unreadable at the install.** `chains/repo:<id>/entries?from=<i>&limit=1` answers 410 with `INLINE_GONE` for each
   collected entry; a clone of the repository at every shard pin and unpinned does not have the 100 objects
   (`git cat-file -e` fails), and the clone cache holds none (F290's rule).
6. **Vault.** The vault copies the feed object holding the entries whole, then its probes see the 410 and, 10 minutes
   later, a probe confirms it: `stripped/feed/...` appears with only the covered entries stripped (0xff rows), every
   other row byte for byte, and `restore plan` on the vault starts the chain from a snapshot past them, or reports it
   stuck if none (the plan's report line). The original's delete is refused by the lock.
7. **No stray.** The sweeper's `InlineStray` page fires for none of the row's keys (`sweeplog.py --grep "sweep inline"`).

**Pass:** steps 2 to 7 each read back from state. **Fail:** any of the 100 objects readable after its window, any
deleted inside it, any fold digest change, a stripped copy before the confirming probe, or any `InlineStray` for a key
the row put.

## Cost

From the GC-on rows on the same install with the same windows (F229's plan table) and the vault account on M7-WP7's
restore row:

| Item | gcon (111 min) | gcon2 (81 min) | This row (about 90 min) |
| --- | --- | --- | --- |
| Containers | $0.18 | $0.11 | about $0.15 |
| Everything else (DO requests, R2, Workers) | $0.13 | $0.06 | about $0.10 |
| Vault account (one Worker on a minute cron, a few hundred R2 ops) | | | about $0.02 (M7-WP7: $0.02) |
| **Total** | **$0.31** | **$0.17** | **about $0.30** |

The `inline/` objects are 100 small packs in two buckets, under a cent at `research/prices.json`'s Class A rate.
`scripts/cost.py` at 2,000 developers prices the base unchanged by F230: the archive at 14 days on a GC chain moves bytes
from the members' DO storage to R2 sooner, and the decision's flip names the case where that raises a cost. **Stop: $2**,
read from `tests/fanout/m2bcost.py` and `tests/fanout/acctcost.py` (vault account) each watch tick; at the stop the row
tears down at once. Every row stops at $10.

## Teardown

Site-off day, the vault Worker and its cron deleted, the vault bucket's objects listed for the results and left under
their lock (the bucket is deleted once the lock allows, or kept for the 35-day read), the row repository deleted, the
shard sweep, and a read-back of scripts, containers and queues by prefix. graft-m2b's sites then run this tree.
