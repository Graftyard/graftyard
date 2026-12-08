# F227: BF-83's S/MIME case on graft-m4a (2026-12-08)

**Verdict: PASS (run r1, graft-m4a, main `0d07179d`). Every case answered as planned, 17 of 17. The row cost $0.04,
there were 0 wasm traps, and the teardown passed.** This closes BF-83's last case, "unsigned then signed commits under
GPG, SSH, and S/MIME"; GPG and SSH passed on graft-m7r (`m7-wp11-bf83.md`). The lead's GO set a $1.00 stop and a
16:45Z end; the chain ran from 12:40:09Z to 12:51:47Z.

Driver: `tests/m7/wp11/smime-m4a.sh chain` (`smime-row.mjs` for the cases, `smime-pats.mjs` for the PATs), from the
plan in `m7-wp11-smime-plan.md`. Logs: `tests/m7/raw/wp11-smime-m4a/` and the site day's under
`tests/am3/raw/fork-smime-site/`.

## A bug found before the row

The merged F227 (`446f347f`) answered 500 from `/rules` for every committer marked x509 on the shard image. gpgsm 2.4.9
rejects three P-384 roots in alpine's `ca-certificates` bundle that are self-signed with SHA-256 ("a 256 bit hash is
not valid for a 384 bit ECC key") and exits 2 for the whole import, although it imported the others [measured: the
built image, `/rules` called locally]. `TestRules` had a one-root bundle and missed it. The fix (`m7-smime-bundle`,
merged as `8905c7cc`) stops reading the import's exit; a root gpgsm did not import can only fail a verification.
`TestRules` now reads the system bundle and fails without the fix. This row ran on that fix.

## Steps

All times are UTC.

| Step | Time | Result |
| --- | --- | --- |
| `state` | 12:40:12 | Edge 59 formats, without 18.28; site a's flags read |
| `image` | 12:40:23 to 12:40:33 | `containers/git` from main `0d07179d` pushed as `graft-m1-site-gitshard-git:smime`, `sha256:99adde9a…`, the digest checked locally before |
| `site` | 12:40:34 to 12:42:14 | Site day from `0d07179d` with the smime image, every live flag kept; site a's flags equal before and after; `readers.py` recorded `0d07179d` on all three sites |
| `edge` | 12:42:15 to 12:47:10 | Edge day from `0d07179d`: the live list plus 18.28, 32.47 and 18.26 (62 formats), `readers.py check` ok first |
| `seed` | 12:47:11 to 12:48:21 | m3-admin's PAT (`site_admin: true`); InstanceAuth read `{"type":"builtin"}` and SCIM `{"enabled":false}`; `seed.mjs`: m7o, m7r1, m7r2 verified at `@bf83.example`, `m7o/bf83` (repository 9764864) |
| `drive` | 12:48:22 to 12:49:32 | 17 of 17, below |
| `edge-back` | 12:49:34 to 12:50:14 | Edge day with the row's `formats.before` (59 formats); every plain binding equals the row's before |
| `pat` | 12:50:16 to 12:50:36 | The m7o, m7r1, m7r2 and m3-admin PATs revoked; `GET /user` 401 with each |
| `teardown` | 12:50:36 to 12:51:16 | The one shard container (`git#0#net:9764864`) stopped; the sweep found none running |
| `traps` | 12:51:17 | 0 wasm traps from 12:40:09Z to 12:51:17Z |
| `cost` | 12:51:37 | graft-m4a $0.04 since 12:40:09Z |

The sites stay on `0d07179d` and the smime image: rolling them back past 0x12.28 would leave them unable to read the
roots the row committed (BF-7's rule).

## Cases

`smime-row.mjs` made, with openssl and P-256 keys: root A, an intermediate under it, and leaves under the intermediate
for `m7o@bf83.example` and for `m7r1@bf83.example` (the latter with `m7o@bf83.example` in its subject's
`emailAddress`); and root B with a leaf for `m7o@bf83.example`. Each commit was signed with `gpg.format=x509`, carrying
the intermediate, and pushed over git by m7o with m7o's address as committer. `main` was protected with administrators
included (m7o is the repository's admin), then `required_signatures` was turned on.

| Case | Answer |
| --- | --- |
| `POST /admin/smime-roots` with a leaf certificate | 422 |
| `POST` root A with m7o's PAT (not a site admin) | 403 |
| `POST` root A as the site admin | 201, `sha256` `8f9b2ed5…`, its DER's digest |
| `GET` after the `POST` | lists root A (`BF-83 SMIME rootA`) |
| #1, signed by root A's leaf for m7o | **200**, "Pull Request successfully merged" |
| #2, signed by root B's leaf (root B not installed) | **405**, "Commits must have verified signatures." |
| #3, signed by root A's leaf whose SAN is m7r1's | **405**, the same |
| #4, unsigned | **405**, the same |
| `DELETE` root A | 204 |
| `GET` after the `DELETE` | an empty list |
| `DELETE` root A again | 404 |
| #5, signed by root A's leaf after the removal | **405**: the known deviation (`design/SHARED.md`, "S/MIME roots") |

Then `required_signatures` and the protection were turned off (204 each). #3 is the subjectAltName check: its
certificate chains to the installed root, and only the SAN refuses it [measured locally against the same image:
`signed: true` for #1's commit, `false` for #3's].

## Spend

`tests/fanout/acctcost.py` for the `graft-m4a` prefix read $0.01 before the edge day and $0.04 at the end, against
the $1.00 stop.
