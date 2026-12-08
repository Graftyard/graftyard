# M7-WP14: the container registry on a local bed (BF-86's registry clause at $0)

Status: **built and passing locally, 2026-12-08, branch `m7-registry-build`, $0.** Not hosted: BF-86's registry row
on graft-m4a waits on the lead's second GO (`m7-wp14-registry-plan.md`, "The hosted row").

The registry is `design/SHARED.md`, "Container registry", and `decisions/DECISIONS.md`, "`container-registry`". Both
runs below use the edge's own wasm (test-faults) and the site's three scripts in local workerd, with local R2 per site,
Pro's cap (90 MB) and 5 MiB parts (`tests/registrybed/run.sh`).

## Real Docker: 21 of 21

`bash tests/registrybed/run.sh` (Docker 29.9.2, `SIZE_MB=500`):

- **The image.** Six layers of 83 MB (498 MB) from a fixed seed, `FROM scratch`. `docker push` took 65 s. After
  `docker rmi`, `docker pull` printed the pushed manifest digest, the pulled image id was the pushed config digest,
  and `docker save`'s six layer tars had the same SHA-256 as before the push. BF-86's "500 MB image" reads as six
  layers of about 84 MB under Pro's 100 MB request body, the lead's ruling; the row's pass line is unchanged.
- **A second push** of the same image: 6 of 6 layers "already exist", and nothing is uploaded again.
- **The tag moves.** A second image pushed to `rmona/big:v1` moves the tag (the edge commits it conditional on the
  digest it read); the first manifest stays by digest; `tags/list` answers `["v1"]`.
- **Refusals.** No credential 401 with `WWW-Authenticate: Basic realm="Graftyard"`. A `read:org` token 403 naming
  `read:packages`. A `read:packages` token pulls a manifest but is refused a push (403 `DENIED`). A user outside an org
  is refused a push into it (403 `DENIED`) and reading another user's package (404 `NAME_UNKNOWN`); the org's admin
  pushes (202). A monolithic upload with the wrong digest 400 `DIGEST_INVALID`, after which no blob is held (404). A
  manifest naming an unpushed layer 400 `MANIFEST_BLOB_UNKNOWN`. A 95 MB chunk 413 `SIZE_INVALID`: "This install
  takes at most 90 MB in one request, the limit of its Cloudflare plan's request body; a layer this size needs the
  Business or Enterprise plan". A new claim of the login `v2` is refused `Reserved` (Names 0x10.6).

## The OCI conformance suite: pull and push 49 of 49

`DRIVE="bash tests/registrybed/conformance.sh" bash tests/registrybed/run.sh`, distribution-spec v1.1.1's conformance
suite as `rmona` with a `write:packages` token:

| Workflows | Ran | Passed | Failed | Skipped by the suite |
| --- | --- | --- | --- | --- |
| Pull and push (gated) | 49 | 49 | 0 | "Get tag name from environment" (no `OCI_TAG_NAME`), and three cross-mount specs: the mount's own `GET`, and automatic cross-mounting enabled or disabled (no `OCI_AUTOMATIC_CROSSMOUNT`) |
| Content discovery and management (not gated) | 24 | 17 | 7 | |

The seven failures are the first cut's gaps (`decisions/OPEN-QUESTIONS.md`, F336 (6)): `tags/list` ignores `n` and
`last` (2), the referrers API is not served (4), and the references setup that pushes a manifest with a `subject`
expects the `OCI-Subject` header in reply (1). Manifest deletes by tag and by digest pass, and `tags/list` reflects
them. A blob `DELETE` answers 405 `UNSUPPORTED`, which the suite accepts as a registry that disallows it, and it skips
the follow-up `GET`.
