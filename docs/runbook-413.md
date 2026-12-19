# 413 runbook: pushes too large for HTTPS

A git push over HTTPS fails when its request body is larger than the install's limit. This runbook says what the
developer sees, why, and how to get the push through. It is the runbook `decisions/DECISIONS.md`, "Pushes over the
plan's body limit get Cloudflare's 413 (2026-10-29)", refers to.

## Two limits, two messages

Cloudflare cuts every request body at the zone plan's limit, and the edge refuses a push a little below it:

| Plan | Cloudflare's body limit | The edge's cap, by default |
| --- | --- | --- |
| Pro | 100 MB | 90 MB |
| Business | 200 MB | 180 MB |
| Enterprise | 5 GB | 4.5 GB |

The edge reads the plan from its `PLAN` variable (`pro`, `business` or `enterprise`; unset means Pro) and its cap from
`EDGE_CAP_BYTES`, which defaults to 90% of the plan limit and must sit below it (`workers/edge/src/lib.rs`, `Config`).
Both are set at install and cannot change after the seal.

**Between the cap and the plan limit**, the edge answers git normally and git prints the refusal:

```
remote: Push refused: over 90 MB, this install's limit for one push over HTTPS.
remote: Split it into smaller pushes, or ask your admin about the Enterprise plan, which takes larger pushes and SSH.
remote: HTTPS stays the default for every other push.
 ! [remote rejected] main -> main (push over HTTPS cap, split the push)
```

On Enterprise, or on any plan where the install turned SSH on, the second line instead reads
`Push this one over SSH: git push git@<host>:<owner>/<repo>.git` (`crates/git/src/smart.rs`, `cap_refusal`).

**Over the plan limit**, Cloudflare answers 413 while git is still sending, before git reads any reply, so no message
from Graftyard can reach the client. Git shows only:

```
error: RPC failed; HTTP 413 curl 22 The requested URL returned error: 413
send-pack: unexpected disconnect while reading sideband packet
```

The exact wording after the first line varies with the git version; the `HTTP 413` is what to look for.

Raising `http.postBuffer` does not help: it changes how git sends, not when it reads the reply.

## What to tell the developer

1. **Push over SSH, if the install has it.** An SSH push reaches the edge over the site's `EDGE` binding, never
   through the zone's body limit, so the HTTPS cap and Cloudflare's 413 do not apply. Its own cap is `SSH_CAP_BYTES`,
   2 GB unless set, and a push past it is refused with `Push refused: over N MB, this install's limit for one push
   over SSH.` The developer adds an SSH key to their account (`gh ssh-key add` or `POST /api/v3/user/keys`) and pushes
   to `git@<host>:<owner>/<repo>.git`. If the install's SSH hostname differs from its web host, the operator tells them
   which one; `graftyard ssh spectrum --hostname` set it.
2. **Split the push.** Push history in parts, oldest first, so each request carries a smaller pack:

   ```
   git push origin <older commit>:refs/heads/main
   git push origin main
   ```

   For a new repository with long history, push every few hundred commits with
   `git push origin <commit>:refs/heads/<branch>`, then the branch tip.
3. **Move large files out.** A single large file cannot be split this way. Use Git LFS, whose uploads go to their own
   endpoint; each object is still one request and must fit under the plan limit.
4. **Enterprise.** A larger plan raises the limit. That is the operator's decision, and the edge's `PLAN` is fixed
   after the seal.

## What the operator checks

- Which plan the zone is on, and what `PLAN`, `EDGE_CAP_BYTES` and `SSH_CAP_BYTES` the edge was deployed with
  (`GET /accounts/<id>/workers/scripts/<edge>/settings`).
- Whether SSH is on: the edge's `SSH_OPTION` is `on` and `graftyard ssh spectrum` created the Spectrum app. A Pro zone
  holds one TCP app on port 22.
- An `--atomic` push may update at most 10,000 refs, and a push's ref commands have their own byte limit; each has its
  own `Push refused:` message that names it, separate from the size cap (`design/SHARED.md`, "Known deviations from
  GitHub").
- A GHES import checks the plan against the repository's pack before it writes anything; see the
  [migration guide](ghes-migration.md).

## Why it works this way

`tests/m0/results/m0-wp6.md`, B0-20 and B0-21, measured it: git saw the edge's message for a 90 MB push against an
80 MB cap, and a bare 413 for a 120 MB and a 150 MB push, on workers.dev and on a Pro zone. Git reads the reply only
after it has written the whole body, so Cloudflare's 413 replaces the edge's answer. Chunked bodies are cut at the same
limit. The decision record's "Flip" line says what would change this.
