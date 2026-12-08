# F227: BF-83's S/MIME case, the plan

Status: **built at $0 on `m7-smime` with the lead's ruling (a) of 2026-12-08; the hosted row passed on graft-m4a the same day (`m7-wp11-smime-row.md`, $0.04).** BF-83's
signature clause, "unsigned then signed commits under GPG, SSH, and S/MIME", ran GPG and SSH on graft-m7r
(`m7-wp11-bf83.md`) and left S/MIME as F227. graft-m7r is gone, so the row runs on graft-m4a.

## What is built (at $0)

`design/SHARED.md`, "S/MIME roots"; `decisions/DECISIONS.md`, "`smime-roots`". The git cache trusts its
`ca-certificates` bundle plus the install's custom roots (Authz 0x12.28, a site admin's, through
`/api/graftyard/v1/admin/smime-roots`), and a commit counts as signed only when its certificate's subjectAltName is the
committer address. Native tests, `TestRules` with gpgsm, plant385 (6 of 6) and edgeboot in both modes pass.

## The hosted row on graft-m4a (after a GO)

A driver in the shape of `tests/m7/wp14/registry-m4a.sh`, one step per call and `chain` with teardown on any non-zero
exit:

1. **state**: every script's deployment, the edge's `FORMATS_ENABLED`, site a's flags.
2. **site**: a site day from main with this branch merged, because sites must read Authz 0x12.28 before the edge
   writes it (`readers.py check m4a`). Every live flag kept; `GRAFTYARD_LAST_PUSH=1` stays as BF-83 set it.
3. **edge**: an edge day adding 0x12.28 and `REPO_FORMAT_RULES` (32.47) to the live `FORMATS_ENABLED`.
4. **seed**: `tests/m7/wp11/seed.mjs` (m7o, m7r1, m7r2 with verified `@bf83.example` addresses and the `bf83`
   repository), and the install's site admin's PAT as the SCIM row's seed stores it.
5. **drive**, from this orb with openssl and gpgsm:
   - An openssl root, an intermediate, and leaves for `m7o@bf83.example` (the SAN), for `m7r1@bf83.example` (a SAN
     naming another account), and one under a second root that is never installed.
   - `POST /api/graftyard/v1/admin/smime-roots` with the root (201), `GET` lists it, and a leaf `POST`ed answers 422.
   - `required_signatures` on for `main`, then four pull requests by m7o, merged in turn: signed by the installed
     root's leaf (200), by the uninstalled root's leaf (405 "Commits must have verified signatures."), by m7r1's leaf
     with m7o as committer (405), and unsigned (405).
   - `DELETE` the root (204), then one more signed pull request answers 405, which is the removed-root deviation.
6. **edge-back**: the edge day with `formats.before`; every plain binding read back equal.
7. **pat** and **teardown**: the PATs revoked (401 on `/user`), every shard container stopped.
8. **traps** and **cost**: wasm traps since `site` (`traps.py`), and the cost from `tests/fanout/acctcost.py`.

**Cost estimate: about $0.10 to $0.40.** Almost all of it is the site day's container time and the wait: the registry
row cost $0.06 for three runs and BF-83 on a fresh install peaked at $1.21 with its own install. The roots are a few KB
of rows, and five merges on one repository move no data worth counting.

**Stop: $1.00**, read with `acctcost.py`, under the row's $10 and the install's $40-a-day caps; teardown on any
non-zero exit.

## Decisions needed from the lead

1. **GO** for the hosted row on graft-m4a with the stop above, after this branch merges.
2. Whether the site day may run from the merged main, which also carries whatever else main holds then (as the
   registry row's did from `078d8cb7`).
