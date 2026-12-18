# M8-WP2: F302, which option gets the first write after idle under 2 s

**The lead chose (1) on 2026-12-18, and it is built (`decisions/DECISIONS.md`, "`colo-resolve`"), with the GraphQL path, a native test and plant 491; its cold-write row rides step 2.** Choice brought to the lead: option (1), a parallel `resolve` on data-center guesses. It costs $0 a month at any
install size, about 2 to 3 agent days to build from the prototype, and one hosted cold-write row of about $0.10 under
the lead's GO. On run 11's stage times it projects 1.6 to 1.8 s at the client; on run 12's, 2.0 to 2.3 s, at the 90%
line (2.2 s). A warm isolate cannot be pinned on Workers, and keeping members awake instead costs $750 to $2,500 a month
for a 50-developer install and $23,000 to $76,000 at 2,000. Accepting the measured 2.7 to 4.2 s costs nothing but needs
an operator decision in `FRAME.md`.

`decisions/OPEN-QUESTIONS.md`, F302, lists three options and chose none (the lead's ruling, 2026-12-06). M8-WP2's
Build asks for the first write after idle within 2 s, or the operator's acceptance of the measured time. This page
compares the three options on time, money and size. The evidence comes from runs 9 to 12
(`tests/m7/results/m7-wp4-bf62.md`) and a $0 local prototype measured in local workerd.

## Options compared

| | (1) Parallel resolve on data-center guesses | (2) Warm isolate | (3) Accept |
| --- | --- | --- | --- |
| Projected client time | Run 11's stages: 1.64 to 1.82 s. Run 12's: 2.03 to 2.33 s with the repository wake, 3.08 s without it. Unchanged when the data center holds no guess | The edge isolate cannot be kept warm. With members kept awake: about 0.8 to 1.3 s [inference from warm reads of 49 to 69 ms] | 2.7 to 4.2 s (runs 9 to 12) |
| Cost a month, 50 developers | $0: Cache API calls are not billed (`research/cloudflare.md`, Cache API row); a wrong guess costs one extra member read | $12.47 per three-member group kept awake; about 200 identity groups: $2,493 around the clock, $751 for 10-hour working days | $0 |
| Cost a month, 2,000 developers | $0 | 6,096 groups (3,072 `Tokens`, 1,024 `Names`, 2,000 `Authz`): $75,996 around the clock, $22,903 for working hours | $0 |
| Size | 2 to 3 agent days from the prototype, then one hosted row, about $0.10 | 3 to 5 days, plus a site day for each site (a keepalive changes the site script) | Half a day of records |
| Risks | Cache API entries last at most an hour and are not guaranteed; a write from a data center with no earlier traffic gets no guess; each match adds up to 50 ms (`COLO_MATCH_WITHIN`) | Contradicts "idle groups bill nothing", `sweep-quiet` and `no-boot-resume`; cannot reach the client's data center | Needs a `FRAME.md` operator decision and a caveat in `design/DESIGN.md`, "Summary" |

The awake-member figures use `scripts/cost.py`'s `DO_GB` (0.125) and `SECONDS` (2,628,000) with
`research/prices.json`'s `cf.do.duration` ($12.50 per million GB-s) and `cf.do.requests` ($0.15 per million). One ping
every 8 s keeps an object under the 10 s idle eviction (`research/cloudflare.md`, hibernation). One awake object uses
328,500 GB-s a month, so a group of three costs $12.32 in duration plus $0.15 in requests. The figures leave out about
$0.99 per group-month of alarm row writes. The group count at 50 developers (4 per developer) is an assumption.

## A new isolate's reads run in series

On a new edge isolate with no guess, a write reads the token, then the login, then `Placement`, then the owner's
`Authz` fold, each waiting on the one before (`workers/edge/src/lib.rs`, `resolve` through `chained` and `link`;
`authenticate_only`). Run 12's `resolve` took 2,257 ms where its reads, run at once, would have taken 1,169 ms. The
repository group is also never woken ahead, because `held_repo` needs this isolate's own caches. Each woken group then
adds one leader read round (270 to 501 ms locally against 49 to 69 ms warm; 499 to 792 ms hosted in run 10).

Option (1) keeps a guess for each of these keys in the data center's Cache API, so a new isolate in the same data
center starts every read and the repository wake at once. A guess never answers by itself. `link` keeps a guessed read
only when the fresh answer before it matches. The token row is still read fresh on every write, so revocation timing
is unchanged.

## The prototype cuts the serial rounds from 9 to 4

The bed is `tests/coldwrite`'s, with member calls held 60, 90 and 150 ms per site. Before each write it resets all three
members of the write's seven groups on a fresh edge script, waits 3 s, and sends `POST /repos/cw/r/issues`. It counts
the serial edge-to-member call rounds before the commit.

| Build | First write after reset, 5 fresh isolates | Serial rounds |
| --- | --- | --- |
| main `c87d65282` | 883, 989, 886, 903, 962 ms | 9 |
| Prototype | 405, 446, 464, 425, 473 ms | 4 |

The bed's round trips are fixed stand-ins, so it proves the shape, not hosted time. The bed's `FORMATS_ENABLED` lacks
32.29, so both builds ended each write in 404 after `tier`, and the commit and render stage is not measured. A
`tests/plaindiff` run, base edge against the prototype, found 47 request pairs and 0 unexpected differences.

Raw output and the prototype's diff (3 files in `workers/edge`, 62 lines added and 15 removed) are in
`tests/m8/raw/f302/`. The prototype does not cover the GraphQL mutation path. It has no native tests, plant, design
text or decision entry, and it has not been through edgeboot.

## What none of the options removes, apart from members kept awake

- One woken leader's read round for each system group: 355 to 1,169 ms for the token read.
- The repository read when no wake runs ahead of it: 277 to 1,153 ms.
- Plan, commit and render: 384 to 502 ms.

So on a slow hosted day, option (1) can still land above 2 s. The 90% rule (`AGENTS.md`, "How to pick work") would then
meet the line at 2.2 s, and anything above that is the operator's acceptance.

## Decision for the lead

Pick one:
- **Build (1)**, then one hosted cold-write row (about $0.10, under a GO) that reads the first write after idle on a
  new isolate in a data center with earlier traffic.
- **Accept the measured 2.7 to 4.2 s** as an operator decision in `FRAME.md`.
- **Build (1), and accept whatever stays over 2.2 s.**
