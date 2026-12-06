# F332 (2): a new fork's first read keys a shard by the fork's own id (design, 2026-12-06)

**Built (2026-12-06, branch `m7-f332`): option (A) only, the lead's ruling; (D) is not built.** This was a plan, not code. The lead's ruling (3) of 2026-12-06 (T-01a17bda): F332's product half is mine, design
only, brought for review. It covers what happened, which side owns the fix, how the edge can know a fork's network
before its first read, and the replay check. The tooling half, F332 (1), is separate: `teardown.py --sweep` kills each
listed shard by its object name.

## What happened (run 4b, `f229u`; measured)

- 07:34:50.076Z: `POST /repos/m2b/f229u/forks` answered 202. The commit point is `AuthzOp::CreateFork` on m2b's
  `Authz`, which writes `ForkCreate { repo: 65554, parent: 65553, network: 65553 }`. graft-m2b's edge does not enable
  Authz 0x12.25, so the edge sent plain `CreateFork`, not `CreateForkPending`, and no pending row was written.
- 07:34:59.047Z: the fork chain's first touch committed (fork index 3: `Genesis`, `Settings`, `Created`, `Refs`). This
  is the entry that writes the core `fork` row (`graftyard_git::tiers::fork`).
- 07:34:59.805Z: the harness's first fetch of `f229uf` (setup's ready check is a `git ls-remote`, then `git fetch`).
  Site a's `GitShard` received `/upload-pack?repo=65554` with no `net=`, and logged `shard rehydrate 65554` with cursor
  `{"chains":[["repo:65554",3]],"network":65554}`. That object is `git#0#net:65554`. Its own lookup mark reads `t1
  found 0/repo:65554#1#f0 by Cached ... Reply in 32 ms`, so that answer came from site a's member.
- 07:35:07Z onward: every shard call for 65554 carried `net=65553` (`shard catch-up stored 65553`).

**Which of the two candidates.** It was not the edge failing to read the row: the gate's access rows carry the `fork`
row (`TierRows::access_rows` reads `settings`, `collaborator`, `fork` and `detached`), and the edge fixes its network
from them (`Repo::fix`). The read that keyed by 65554 was a **read of a member that had not yet applied fork index 3**.
The access read is a follower read (`family::follower_query`: `rows.access` is served by any member), and the commit
at 07:34:59.047Z was 0.76 s before the fetch. A follower applies an entry when the leader's next AppendEntries brings
the commit, about `CALL_DEADLINE` (1 s) later on a quiet group (R40's measurement). So the follower the spread read
picked answered a fold with `Settings` absent and no `fork` row. Rows with no `settings` read as private, and the
owner, m2b, administers it, so the gate allowed the fetch with network `of_root(65554)` and the shard call went out
without `net=`. [inference from the timestamps and the code; the member that answered the gate is not in the logs,
because the edge logs no spread trace on graft-m2b. A `x-graft-spread` trace on the next hosted read of a new fork
settles it.]

The edge's own rule in `api::read_repo` and `fresh_gate_on` is right for a fork that has a `fork` row. The gap is a
fork chain with no row yet: the edge cannot tell "a root" from "a fork whose row this member has not applied", so it
takes the first.

## What a fork-named shard costs

`git#S#net:<fork>` is a full shard object with a container. It rehydrates from the fork's own chain only, so it never
serves a later request: those carry `net=<root>`. A client request (`Caller::Client`) started it, so its inactivity
timeout is F168's 6 h, not `PROMOTE_LAPSE`. One per new fork whose first read lands on a lagging member. It also wrote
its own disk with refs keyed to the wrong network, but no pack: no `Refs` with a pack was in its log yet, and a shard
writes nothing to the buckets. It is a cost bug, not a correctness bug. Every later read uses the right shard, and no
answer it gave was wrong: the advertised refs are the fork's own.

## Options

| | How the edge knows the network | Owner | Cost |
| --- | --- | --- | --- |
| (A) The pending row, everywhere | The owner's `Authz` holds `ForkPending { network }` from the 202 (0x12.25, `fork-pending`). The gate already reads the owner's fold for `pending`; it fixes the network from the pending row when the chain has no `fork` row | Edge, read side only | None new: 0x12.25 is built and merged. It needs FormatsEnable for 0x12.25 and 32.62 on each install, which graft-m2b lacks |
| (B) `RepoOwner`'s network | `Names` 0x10.4's `RepoOwner` row names the network (`repoNetwork`), written by the finisher before the first touch. The gate reads `Names` for an id-only route already (`repo_by_id`); the `o/r` path would read it too | Edge | One more `Names` read on every fork's gate miss, or only when the rows hold no `fork` and no `settings` |
| (C) Refuse briefly | A chain whose rows hold `Genesis` but no `fork` row, or no `settings` row at all, answers 503 `retry` to a git read until its `created` row is there | Edge | A retry for every early clone. A fresh repository's first read (no `settings`, not a fork) would get it too, unless (A) or (B) tells them apart |
| (D) Leader read for an empty chain | When the access rows hold no `settings` row, read again from the leader (`fresh`) before deciding | Edge | One extra round trip on every brand-new repository's first read |
| (E) The shard rejects a fork's call without `net=` | The shard reads `Genesis.network` on its first catch-up and refuses a `repo=` that is a fork | Site (`GitShard`) | It still starts the container to find out, so the cost stays |

**Recommendation: (A), with (D) as the fallback while 0x12.25 is off.**
- (A) uses data that is already authoritative: the pending row commits in the same `Authz` entry as `ForkCreate`,
  before the 202. The gate already reads the owner's fold. On an install with 0x12.25 on, a fork's first read keys
  by the root's network even when no member of the fork chain has applied anything. The change is one line in
  `fresh_gate_on` and `api::read_repo`: `repo.fix(fork_row.or(pending_row).map(|n| n.network))`.
- (D) covers an install without 0x12.25, as graft-m2b is today. A follower answer with no `settings` row is either a
  brand-new chain or a lagging follower, and both are rare and cheap to read again from the leader. The leader's fold
  has the `fork` row once the first touch committed, which is before any client can see the fork's refs.
- (B) works too, but adds a `Names` read on the `o/r` path that `fork-network-read` chose to avoid. (C) breaks clients
  that clone the moment a fork answers. (E) does not save the container.

**Which side owns it.** The edge: the gate decides the network, and `Repo::fix` is its only writer. The sites and the
shard do not change. No `decide` changes, so no new refusal meets committed history.

## Replay check

No `decide`, fold or format change, so AGENTS.md's replay rule does not apply: nothing new runs on committed history.
The checks would be:
- An edge native test on `Repo::fix`. A fork's rows with no `fork` row and an owner fold with a pending row fix the
  root's network. Rows with no `settings` row trigger the leader read. Rows with a `fork` row are unchanged. A root
  is unchanged.
- Both edgeboots, since the edge changes.
- `tests/f324bed/run.sh`, which already drives a pending fork in local workerd. Extend it with a fetch of the fork
  within one second of its 202, and assert that only `git#S#net:<root>` objects exist (the bed's shards are in local
  workerd, so the shard names can be listed).
- Hosted, on the next fork row: a fetch of a new fork within a second of its create, then the container list. Only
  `git#S#net:<root>` should be running.

## Open

- The `x-graft-spread` trace that names the lagging member. I'm confident in the inference, but it is not measured.
- Whether graft-m2b should get 0x12.25 and 32.62 on its next edge day. It needs a site day with the 0x12.25 reader
  first (the readers check).
