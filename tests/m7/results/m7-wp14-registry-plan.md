# M7-WP14: BF-86's container registry clause, the plan

Status: **GO for the $0 build given 2026-12-08, with the rulings below; built on `m7-registry-build` and passing locally (`m7-wp14-registry-bed.md`). The hosted row waits on a second GO.** BF-86's last clause: "`docker push` and `pull` of a 500 MB image ... The
image round-trips byte for byte" (`build/BUILD-PLAN.md`, M7-WP14).

## What the design said before the build

- `design/SHARED.md`, "Surfaces, tiers, and oracles", `packages-container` (T1): `docker login HOST && docker push
  HOST/o/img:tag && docker pull`, "OCI distribution over blob-store blobs, manifests by digest, tags as conditional
  records added at T1 [inference]". `rest:packages` (the listing) is T2 and stays out.
- `_registry` is in `RESERVED`; `read:packages`, `write:packages` and `delete:packages` are named `ScopeSet` bits
  (Tokens 0x11.6).
- **Nothing serves `/v2/`.** No route, no package rows, no OCI types. DESIGN says nothing about the registry beyond
  the `ImageRef` of its own container images.
- GHES 3.22 serves its Container registry only with subdomain isolation, at `containers.HOSTNAME`, with a classic PAT
  (`read:packages` to pull, `write:packages` to push), Docker Image Manifest V2 schema 2 and OCI manifests, private by
  default [doc: https://docs.github.com/en/enterprise-server@3.22/packages/working-with-a-github-packages-registry/working-with-the-container-registry].
- Limits that shape it: a request body is 100 MB on Free and Pro, 200 MB on Business
  (https://developers.cloudflare.com/workers/platform/limits/), the edge caps itself at 90% of that, and `BLOB_MAX` is
  100 MiB. Docker sends a layer as one `PATCH` (or a monolithic `PUT`), so **no single layer over the cap can be pushed
  on Pro**. Cloudflare's own Workers registry has the same limit and works around it with a separate chunking pusher
  (https://github.com/cloudflare/serverless-registry, "Known limitations").

## What to build (at $0)

1. **Routes** on the edge, behind their format: OCI distribution's pull and push subset, `GET /v2/`, `HEAD`/`GET
   /v2/<owner>/<name>/blobs/<digest>`, `POST .../blobs/uploads/` (with `?digest=` monolithic, and cross-mount answered
   202 as a plain upload), `PATCH` and `PUT .../blobs/uploads/<id>`, `HEAD`/`GET`/`PUT .../manifests/<ref>`, and
   `GET .../tags/list`. Errors in the spec's `{"errors": [{code, message}]}` form (`BLOB_UNKNOWN`, `DIGEST_INVALID`,
   `MANIFEST_BLOB_UNKNOWN`, `NAME_UNKNOWN`, `DENIED`, `UNAUTHORIZED`, `SIZE_INVALID`).
2. **Auth.** `GET /v2/` answers 401 with `WWW-Authenticate: Basic realm="Graftyard"`; Docker then sends the login and
   classic PAT as Basic on every call. `usertok::classic_need` gains `read:packages` for reads and `write:packages`
   for writes (`write` includes `read`). A package belongs to its namespace owner: a user's to the user, an org's
   pulled by its members and pushed by members with write, as GHES's default for a package not linked to a repository.
3. **Blobs** in the owner's placement buckets under a new key `oci/<owner>/<sha256>`, put through the edge's streamed
   tee (`PackStore::place_streamed`'s multipart parts, two buckets in two regions, no `validate`), hashing in the
   stream, so no layer enters wasm memory whole. An upload's state (each bucket's multipart id, parts, bytes and the
   SHA-256 so far as a running hash of complete parts) lives in an `oci-upload/` object in the owner's home bucket,
   as the pack upload journal does, so the sweeper can abort a dead one. The final `PUT ?digest=` completes the
   uploads only if the digest is the bytes' SHA-256, then writes the `Committed` marker: a blob is served only once
   two buckets hold it.
4. **Manifests and tags as rows** on the owner's `Authz` chain (one new op, `PutPackageManifest {package, digest,
   media type, bytes, blobs, tag}`, and its delete), under a new Authz format. The edge checks that every blob the
   manifest names is committed before it commits; `decide` refuses a manifest over 4 MiB (GHCR's limit) and a tag
   move that is not conditional on the tag's current digest, which is SHARED's "tags as conditional records".
5. **Host.** Serve `/v2/` on `containers.<host>` (GHES's form) and on the install host itself, which is what a
   workers.dev install like graft-m4a has. The second needs `v2` reserved for new logins, as GHES reserves it for
   Docker without subdomain isolation (`RESERVED_NEW`, a Names format).
6. **The cap.** A layer `PATCH` or `PUT` over the edge cap answers 413 `SIZE_INVALID` naming the plan limit and
   Business or Enterprise, before any byte is stored.
7. **Design first:** SHARED's `packages-container` row and a "Container registry" paragraph, DESIGN's request-body
   row, a `container-registry` decision, an F row for the gaps, and a plant over the digest check, the committed-blob
   check and the conditional tag.

Not in the first cut (the F row): `rest:packages` and the web pages, a package linked to a repository and its
permissions, anonymous pulls of public packages, the bearer token service, cross-repository mounts, referrers, the
vault's copy and restore of `oci/` objects, a sweep of unreferenced layers, and layers over the body cap.

## Local checks (at $0)

- Native: the upload state machine (digest mismatch refused, parts tiled, resume), the manifest parse and its blob
  list, and the Authz op's `decide` (conditional tag, unknown blob, size), replayed on committed history.
- `tests/registrybed`: samlbed's bed (coldwrite's three sites, one edge, local R2) with the new formats, driven by
  **real Docker** (29.9.2 is in the orb; 127.0.0.1 is an insecure registry by default):
  - `docker login`, then a **500 MB image of six random layers of about 84 MB** pushed and pulled back after `docker
    rmi`; the pulled image's `docker save` layers equal the pushed ones byte for byte and the manifest digest is the
    same;
  - a second push of the same image moves nothing (`HEAD` 200 for each layer);
  - no token 401, a `read:org` PAT 403 naming `read:packages`, a `read:packages` PAT pulls but cannot push, another
    user's push into an org it is not in 403, a `PUT ?digest=` with the wrong digest 400 `DIGEST_INVALID`, a manifest
    naming an unpushed layer 400 `MANIFEST_BLOB_UNKNOWN`, and a 120 MB single layer 413 with the message.
- The OCI distribution-spec conformance suite (`opencontainers/distribution-spec/conformance`, Go) against the bed,
  pull and push workflows; the content-discovery and management parts we do not build are expected to skip or fail
  and are listed.
- `bash tests/edgeboot/run.sh` and `PRODUCT=1 bash tests/edgeboot/run.sh`.

## The hosted row on graft-m4a (after a second GO)

- **Steps.** A site day from main (the sites verify the new Authz op) and an edge day adding the registry's formats;
  InstanceAuth builtin and SCIM off read first. A seeded user's `write:packages` PAT (stored and revoked through
  `/_bed/identity`, as the SCIM row's admin PAT was). From this orb, `docker login` to the edge's workers.dev host,
  push the same six-layer 500 MB image (built from a fixed seed so its digest is known), `docker rmi`, pull, and
  compare layers and digest; one refused push with a `read:org` PAT; then teardown: the edge back to its formats with
  every plain binding equal, the PAT revoked, and the `oci/` objects deleted from the buckets over R2's S3 API.
- **Cost estimate: about $0.10 to $0.30.** The data is cents: 500 MB into two buckets is about 1 GB stored for under
  a day (well under $0.01) and about 400 multipart class A operations ($0.002); the pull's egress is free. Most of
  it is the site day's container time and the wait, as on the SAML row ($0.05) and SCIM's rerun ($0.06).
- **Stop: $1.00**, read with `tests/fanout/acctcost.py`, and teardown on any non-zero exit.

## Decisions needed from the lead

1. The **ids**: one Authz format (the next is 0x12.27), one Names format for `v2` (0x10.6), an F number for the gaps,
   a plant number, and the decision name `container-registry`.
2. **Host:** `/v2/` on the install host as well as `containers.<host>`, with `v2` reserved (recommended, because
   graft-m4a has no `containers.` host), or `containers.<host>` only and a custom hostname for the row.
3. **"A 500 MB image"** read as six layers of about 84 MB each, under Pro's 100 MB body limit, with a single layer
   over the cap refused 413 and recorded as a gap; or a chunked-upload client, which Docker itself is not.
