# idlebed

What a woken repository follower's first write read costs, at BF-62's size, in local workerd on the site's own build
(`tests/m7/results/m7-wp4-bf62.md`, "The idle restarts after the sixth run, traced").

It reuses F276's bed: `B=<dir on disk> bash tests/f276bed/run.sh` brings up three site scripts and an edge, makes
`repo:65536` and seeds each member to about 422 MB of 1,800-byte comment rows. Then, against the bed's front:

```
F=http://127.0.0.1:8811
node tests/idlebed/probe.mjs $F warm            # each follower's narrow write read, timed
for s in 1 2; do curl -s -X POST "$F/m?site=$s&chain=repo:65536&path=/reset"; done   # a restart, as an eviction is
# lead the group again with a git advertisement through the edge (`tests/f276bed/ab.sh`, `refs`), then
node tests/idlebed/probe.mjs $F cold            # the first write read of each new boot
KIND=access node tests/idlebed/probe.mjs $F a   # the read gate's access rows alone, which build no account index
```

`probe.mjs` sends each follower the read the edge sends for `POST issues/{n}/comments` (`write_tier_rows`), with
`index: true`, and prints one JSON line with each member's role and boot and each read's time and answer kind.

`sysgroups.mjs` is one trial of the edge's system reads (F302 after BF-62 run 9): it resets every member of the
write's `Tokens` and `Names` groups (RESET=1) or leaves them, waits GAP s, sends `POST issues/4/comments` through
the edge twice, and prints each write's `server-timing` and `x-graft-spread` (each `auth` and `resolve` leader read
by group, with its ms and answer) and each reset member's trace split.

```
node tests/idlebed/sysgroups.mjs $F <bed dir> <label> [GAP=3] [EDGE=0] [RESET=1]
```

`cold.mjs` is one cold trial as `tests/m7/results/m7-wp4-bf62.md`, "Fix (a)", ran it: it resets both followers, waits
until each new boot names the leader (a reset follower knows none until a request wakes the group, and a read before
then answers `notLeader` without building anything), then times each follower's first `write: true` read of the boot.

```
T=$(node -e "console.log(require('<bed dir>/seed.json').token)")
for n in 1 2 3; do node tests/idlebed/cold.mjs $F $T cold$n; done
```

