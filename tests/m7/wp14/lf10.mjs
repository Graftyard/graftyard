// F326's hosted read (`decisions/OPEN-QUESTIONS.md`, F326; the lead's GO for BF-86's SAML row, 2026-12-06): REST
// `GET /api/v3/repos/{o}/{r}/pulls/{n}/commits` on graft-m4a's edge after the row's edge day, the route fork row fh9's
// lf10 found answering 404. fork.mjs's lf10 needs a fork-mode a3 task's draft; this reads the same route on a pull
// request of its own: a private repository m3org/<name> made by m3-admin, two commits on a branch, the second carrying a
// `Graftyard-Session:` trailer, and a pull request from it.
//
//   node tests/m7/wp14/lf10.mjs <out dir> <name> [replies dir]
//
// Pass: m3-admin's read answers 200 with the branch's two commits oldest first, the trailer readable from the second's
// message, each item's sha equal to the branch's; an anonymous read of the private repository's route is 404. The 200
// reply is written to <replies>/f326-pulls-commits.rest.json for validate.py. The repository is deleted at the end, pass
// or fail. Prints `VERDICT lf10 PASS|FAIL <why>`; no token is printed (`lib.mjs`'s `scan`).
import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { EDGE, Git, api, log, scan, sleep, tokens } from "../../am1/hosted/lib.mjs";

const [out, name, replies] = process.argv.slice(2);
if (!out || !name) { console.error("usage: lf10.mjs <out dir> <name> [replies dir]"); process.exit(2); }
mkdirSync(out, { recursive: true });
const R = `m3org/${name}`, V3 = `/api/v3/repos/${R}`;
const admin = tokens.admin;
const fails = [];
const ev = (v) => { appendFileSync(join(out, "lf10.jsonl"), scan(JSON.stringify(v)) + "\n"); log(JSON.stringify(v)); };
const check = (ok, what) => { ev({ check: what, ok }); if (!ok) fails.push(what); };

try {
  const made = await api("POST", "/api/v3/orgs/m3org/repos", admin, { name, private: true, auto_init: true });
  ev({ create: R, status: made.status });
  if (made.status !== 201) throw new Error(`create ${made.status}`);
  const g = new Git(R).as(admin);
  for (let i = 0; !g.clone().ok; i++) { if (i > 10) throw new Error("clone"); await sleep(3000); }
  const shas = [];
  for (const [i, msg] of ["f326 one", `f326 two\n\nGraftyard-Session: ${EDGE}/${R}/_graftyard/sessions/f326-row`].entries()) {
    writeFileSync(join(g.wt, `f326-${i}.txt`), `${i} ${Math.random()}\n`);
    g.run(["add", "-A"]);
    g.run(["commit", "-q", "-m", msg]);
    shas.push(g.run(["rev-parse", "HEAD"]).out.trim());
  }
  const push = g.run(["push", "-q", "origin", "HEAD:refs/heads/f326"]);
  ev({ push: push.ok });
  if (!push.ok) throw new Error("push");
  const pr = await api("POST", `${V3}/pulls`, admin, { title: "F326 row", head: "f326", base: "main" });
  ev({ pull: pr.status, number: pr.body?.number });
  if (pr.status !== 201) throw new Error(`pull ${pr.status}`);
  let r;
  for (let i = 0; i < 6; i++) { r = await api("GET", `${V3}/pulls/${pr.body.number}/commits`, admin); if (r.status !== 503) break; await sleep(5000); }
  const items = Array.isArray(r.body) ? r.body : [];
  const trailer = items.map((c) => c.commit?.message?.match(/^Graftyard-Session: (\S+)$/m)?.[1]).find(Boolean);
  ev({ pr_commits: r.status, n: items.length, shas_match: JSON.stringify(items.map((c) => c.sha)) === JSON.stringify(shas), trailer: trailer?.replace(EDGE, "<edge>") ?? null });
  check(r.status === 200, `m3-admin's GET pulls/{n}/commits answers 200 (${r.status})`);
  check(items.length === 2 && JSON.stringify(items.map((c) => c.sha)) === JSON.stringify(shas), "the branch's two commits, oldest first");
  check(trailer === `${EDGE}/${R}/_graftyard/sessions/f326-row`, "the second commit's Graftyard-Session trailer reads back");
  if (replies && r.status === 200) {
    mkdirSync(replies, { recursive: true });
    writeFileSync(join(replies, "f326-pulls-commits.rest.json"),
      JSON.stringify({ method: "GET", path: "/repos/{owner}/{repo}/pulls/{pull_number}/commits", status: 200, body: r.body }));
  }
  const anon = await api("GET", `${V3}/pulls/${pr.body.number}/commits`, null);
  ev({ anonymous: anon.status });
  check(anon.status === 404, `an anonymous read of the private repository's route is 404 (${anon.status})`);
} catch (e) {
  fails.push(String(e.message ?? e));
} finally {
  ev({ delete: R, status: (await api("DELETE", V3, admin)).status });
}
console.log(`VERDICT lf10 ${fails.length ? "FAIL" : "PASS"} ${fails.join("; ")}`);
process.exit(fails.length ? 1 : 0);
