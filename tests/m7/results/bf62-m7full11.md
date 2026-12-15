# BF-62 on graft-m7full11: Cloudflare refused workers.dev for site c's probe, so nothing ran

graft-m7full11 (2026-12-15, main `b9c6bc22`, STOP $160) stopped in `sites` at 18:20:46Z. Sites a and b went in on
their first tries. Site c deployed both phases each time, then `sites add` started its latency probe
(`graft-m7full11-site-c-probe`), and the API answered `POST /workers/scripts/<probe>/subdomain` with HTTP 500, code
10013 "An unknown error has occurred", on all three tries 70 s apart. `sites add` rolled site c back each time. The
chain tore down with an empty read-back at 18:25:05Z, $0 at the last read before teardown.

| Step | Orb clock |
| --- | --- |
| Chain start | 18:13:37Z |
| `sites`: a and b recorded, c refused on tries 1 to 3 | 18:15:20Z to 18:20:46Z |
| Teardown done, empty read-back | 18:25:05Z |

## The refusal is the account's, not the row's

A bare script uploaded by hand after teardown (`export default { fetch() {...} }`, no bindings) got the same 10013 on
the same POST at 18:25, 18:26 and 18:27; its upload and `GET /workers/subdomain` succeeded, and an existing script's
`GET .../subdomain` read back `enabled: true`. No Cloudflare status incident named Workers or workers.dev at the time.
The probe needs a workers.dev route, so no `sites` step can pass until that POST is accepted again; graft-m7full10's
site c took the same call at 17:57 without trouble.

The next row starts once a bare script's workers.dev enable is accepted again.
