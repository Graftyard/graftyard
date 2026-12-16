// dfbed's front (`run.sh`): `/mk` and `/m` go to site 0's script, which calls any site's member by binding; every other
// request goes to the one edge, under the edge's `HOST` (cb.example), which serves its API only there.
export default {
  async fetch(req, env) {
    const url = new URL(req.url);
    if (url.pathname === "/mk" || url.pathname === "/m") return env.SITE0.fetch(req);
    if (url.hostname !== "cb.example") {
      url.hostname = "cb.example";
      url.port = "";
      req = new Request(url, req);
    }
    return env.EDGE0.fetch(req);
  },
};
