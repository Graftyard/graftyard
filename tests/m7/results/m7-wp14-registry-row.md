# M7-WP14: BF-86's container registry clause, hosted on graft-m4a

**Verdict: PASS (2026-12-08, run r3, graft-m4a, main `078d8cb7`). The image round-trips byte for byte. The row cost
$0.06 for all three runs, 0 wasm traps, and the teardown passed.** The lead's second GO set a $1.00 stop and a 16:45Z
end; r3's chain ended at 10:56Z.

The registry is `design/SHARED.md`, "Container registry". The driver is `tests/m7/wp14/registry-m4a.sh` (`ldap-m4a.sh`'s
chain: a spend check before and during each step, and `down` on any non-zero exit), with `registry-row.mjs` (the seed,
Docker and the PATs) and `ocidown.py` (the `oci/` teardown). Raw logs, scrubbed: `tests/m7/raw/wp14-registry-m4a`,
`-r2` and `-r3`.

## r3: R1 to R6 pass

Edge day from main `078d8cb7`: the live FORMATS_ENABLED plus 17.6, 18.27 and 16.6, and SCIM's 18.26 so the seed could
read the SCIM setting. The sites already ran `078d8cb7` from r1's site day, so `readers.py check` passed and r3 made no
site deploy. The seed read InstanceAuth `{"type":"builtin"}` and SCIM `{"enabled":false}`, then seeded user `regrow1`
(7880001) with a `write:packages` PAT and a `read:org` PAT (Tokens 0x11.6). Docker 29.9.2 ran from the orb against the
edge's `workers.dev` host.

| Step | Result |
| --- | --- |
| R1 | `GET /v2/` with no credential: 401, `WWW-Authenticate: Basic realm="Graftyard"` |
| R2 | `docker login` with the `write:packages` PAT: Login Succeeded |
| R3 | A 504 MB image, `FROM scratch`, of seven random 72 MB layers from a fixed seed, pushed as `regrow1/big:v1` in 60 s: manifest `sha256:e0da6bd9...c80a5f` |
| R4 | `docker rmi`, then `docker pull` in 12 s: the same manifest digest, the same image id (config digest), and `docker save`'s 7 layer tars with the same SHA-256 as before the push |
| R5 | A second push: 7 of 7 layers "Layer already exists" |
| R6 | The `read:org` PAT: 403 `DENIED` "This operation needs the read:packages scope", `X-Accepted-OAuth-Scopes: read:packages` |

Teardown: the edge back to its 59 formats with every plain binding equal to the row's before. The three PATs were
revoked (`GET /user` 401 with each). The 18 `oci/7880001/` objects in each site bucket (504.1 MB per bucket: 7 layers,
the config, the manifest, their records) were deleted, with none left and no open upload. Every shard container
stopped. 0 wasm traps from 10:28:04Z to the end on the edge and sites a to c.

## Layers of 72 MB, not 84 MB: graft-m4a's cap is 80 MB

r2 pushed six layers of 83 MB, and the edge refused each with 413 `SIZE_INVALID`: "This install takes at most 80 MB in
one request, the limit of its Cloudflare plan's request body; a layer this size needs the Business or Enterprise plan".
graft-m4a's edge sets `EDGE_CAP_BYTES` to 80,000,000, below Pro's default of nine tenths of 100 MB, so a layer must be
under 80 MB there. That refusal is the designed one: the layer was refused before any of its bytes were stored, and
`oci-down` found only the two upload-state objects per bucket. r3 used seven layers of 72 MB, which keeps the "500 MB
image" and the round trip, as the lead's ruling read the row (layers under the install's cap, F336 (9)).

## The runs

| Run | Ended at | What stopped it | Teardown | Cost |
| --- | --- | --- | --- | --- |
| r1 | `seed` | The SCIM setting answered 503: its Authz 0x12.26 was not enabled on this edge, so the seed could not read SCIM as off and stopped (exit 3) | passed | $0.04 (r1's site day) |
| r2 | `drive` | 83 MB layers over graft-m4a's 80 MB cap (above); R1, R2 and R6 passed | passed, except the driver's own check: after `edge-back` it also expected 401 on `/v2/`, which answers 404 with the registry off. The PATs were revoked (`GET /user` 401) and the check was dropped | $0.02 |
| r3 | done | | passed | $0.01 |

All three runs together cost $0.06 on graft-m4a (`acctcost.py` from 10:28:04Z to 10:57:35Z).
