// Each voter's client calls by route since its object started (`/stats?summary=1` `inbound`), for the routes a
// command's commit takes: `/commit`, `/commit_many`, `/outcome`, `/outcome_by_request`. One JSON line. Phase 2 read
// these to find what the leader held per command (`tests/m7/results/f334-front-plan.md`, "Phase 2 on the bed").
//   MEMBER_FRONT=http://127.0.0.1:8851 M7W4=$B/k node tests/frontbed/routes.mjs [CHAIN]
import { statuses, voter } from "../m7/wp4/lib.mjs";

const chain = process.argv[2] ?? "repo:65536";
const out = [];
for (const s of await statuses(chain)) {
  const st = (await voter(chain, s.site, "/stats?summary=1", undefined, 15_000).catch(() => ({ v: {} }))).v ?? {};
  const inb = st.inbound ?? {};
  out.push({ site: s.site, role: s.role ?? null, term: s.term ?? null,
    calls: Object.fromEntries(["/commit", "/commit_many", "/outcome", "/outcome_by_request"].map((k) => [k, inb[k] ?? 0])) });
}
console.log(JSON.stringify({ routes: out }));
