// LR-8b's paging destination (`tests/m8/results/lr8b-plan.md`): stands in for PagerDuty. Answers 200 to any path and
// logs one JSON line per request (path and body), which the harness reads with `wrangler tail`. `/in` takes pages,
// `/hb` the heartbeat.
export default {
  async fetch(req) {
    const url = new URL(req.url);
    const body = req.method === "GET" ? "" : (await req.text()).slice(0, 4000);
    console.log(JSON.stringify({ lr9hook: url.pathname, at: new Date().toISOString(), body }));
    return new Response("ok\n");
  },
};
