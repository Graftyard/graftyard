// The anchored bed's front (`anchor.sh`): the one address the CLI and the drivers reach the install at. `/m`, `/mk`
// and `/f276throw` go to site 0's script (`site.mjs`); `/ops?cron=C` runs `graft-ops`' scheduled handler once (the
// real `workers/ops` build) through its service binding, as a Cron Trigger would; everything else goes to the edge,
// with `/api/v3/` on the edge's `HOST`, as graft-front passes it on.
export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    if (["/m", "/mk", "/f276throw"].includes(url.pathname)) return env.SITE0.fetch(req);
    if (url.pathname === "/ops") {
      const r = await env.OPS.scheduled({ cron: url.searchParams.get("cron") ?? "*/5 * * * *", scheduledTime: Date.now() });
      return Response.json(r);
    }
    if (url.pathname.startsWith("/api/v3/")) {
      url.hostname = env.HOST;
      req = new Request(url, req);
    }
    return env.EDGE.fetch(req);
  },
};
