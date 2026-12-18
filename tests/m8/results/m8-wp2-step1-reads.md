# M8-WP2 hosted step 1: the $0 reads

**R55 and F134 pass on records; F178 and F341 found nothing to judge and move to steps 2 and 3.** Step 1 of
`tests/m8/results/m8-wp2-hosted-plan.md`, run 2026-12-18 10:10 to 11:30Z under the lead's GO, read only: Cloudflare
GraphQL analytics, Workers Logs and R2 listings. No deploy, no write, no Terraform, no zone call. Cost: $0 (reads are
not billed). The scripts and raw output are in `tests/m8/raw/step1/`.

## R55: an idle hour on graft-m6a reads 0.03% of 11Z's Member active time

graft-m6a's sites have run `a596748a`, which carries `quiet-failures` (`1d180e5b7`), since its site day of 2026-12-01
15:36Z, and the install has had no load since. The baseline is site a's `Member` active time in the 11Z hour of
2026-11-24: 2,184,558 s (`m6a-baseline-hours.txt`). In the 401 hours from 2026-12-01 18Z to 2026-12-18 10Z, site a's
`Member` active time had a median of 84 s an hour and a maximum of 656 s (2026-12-05 13Z), all four sites together at
most 690 s (`m6a-hours.txt`). The maximum is 0.03% of the baseline, under the row's 1% line [measured].

The 615 unjoined third members of 2026-11-24 were joined by repair that day (`tests/m6/results/m6-wp1.md`, "Second
stop, by repair"), and BM-6's `before` on 11-30 counted 4 chains with an unjoined member. So the hours read are an idle
install with few half-made chains, not 578 of them. The fix's effect on many half-made chains is shown by
`tests/quietbed/run.sh`. The row's other question, whether a leader with no joined follower should stand down, stays
a design question.

## F134: graft-m2b's idle hours write about 4,000 rows an hour on site a

graft-m2b's sites have run `c25067cd`, which carries `idle-stall` (`017813496`), since 2026-12-12 06:59Z
(`tests/m7/raw/vault13/siteoff.log`). The 148 hours from 07Z that day to 11Z on 12-18 had no row on the install. They
read (`m2b-hours.txt`):
- `Member` rows written, all sites: median 11,174 an hour, maximum 56,338 (2026-12-12 23Z);
- site a alone: median 4,060 an hour, maximum 49,143.

Before the fix, 2026-11-25 and 11-26 read up to 2,281,430 rows an hour (`m2b-before-hours.txt`). The row's symptom was
about 150,000 an hour on site a with no load. No idle hour since the fix comes within a third of it, so `idle-stall`
holds hosted [measured]. The 12-12 23Z hour's 49,143 site-a rows also read 8.6 million rows; it is one hour in 148 and
was not traced.

## F178: no clone-cache R2 read failed in a week

Workers Logs from 2026-12-11 12:00Z to 2026-12-18 11:00Z hold no `cacheRead` line on graft-m2b, graft-m3f or
graft-m4a (28 six-hour windows each, none full; `f178.jsonl`). In the same span they hold 1,077 `upload-pack` lines on
m2b, 17 on m3f and 0 on m4a. So too few clones ran to meet one R2 read error, at about one in 30 clones. The row's
check moves to step 2's 30-clone loop on graft-m4a.

## F341: graft-m3f's feed ran rounds, but no chain moved

graft-m3f has run `3c2ffcebf`, with `feed-round-lease` (`d15cd18a5`) and the watchdog (`2122be49a`), since its site
day of 2026-12-11 23:00Z. Every site's crons read `[]`, and the watchdog keeps the feed going:
- In the 24 hours after the day, site a logged 2,626 `export_round` claims and 2,666 lease ends (Workers Logs).
- The export bucket holds 11 `export/` objects, all from 23:02 to 23:16Z on 12-11, with 11 distinct etags and a state
  cursor at minute 29950516 seq 1 (`m3f-export.json`).

So no chain moved after the site day's own writes, and the row's condition, a day of rounds over 10 s with no
repeated object, has nothing to read. F341 moves to step 3, whose hour of pushes on m3f writes feed rounds to read.
graft-m2b has no export bucket, and graft-m7h's 72 objects are 14 minutes old and belong to its sealed row.

## Next

Step 2 on graft-m4a, from main at its start, now carrying F178's clone loop and the F302 cold-write row the lead added.
