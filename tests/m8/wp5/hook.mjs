// M8-WP5 LR-5 paging destination on the runner account (`tests/m8/wp5/lr5.sh`; LR-8b's `tests/m8/lr9/hook.mjs`, F394): stands in for PagerDuty. Answers 200 to any path and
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
