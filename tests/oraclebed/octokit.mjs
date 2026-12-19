// oraclebed's Octokit oracle (`run.sh`): @octokit/rest (tests/m0/wp15's install) against the install's /api/v3, as
// an Octokit-based integration calls a GHES host. Reads, writes, and `paginate` over a list longer than one page,
// which follows the `Link` header the edge sends. Prints `ok <call>` or `FAIL <call>: <error>` and exits 1 on any FAIL.
// The token comes in OB_TOKEN.
//   OB_TOKEN=<pat> NODE_PATH=tests/m0/wp15/node_modules node tests/oraclebed/octokit.mjs <https base> <owner> <repo>
import { createRequire } from "node:module";

const require = createRequire(`${process.env.NODE_PATH}/`);
const { Octokit } = require("@octokit/rest");
const [BASE, owner, repo] = process.argv.slice(2);
const o = new Octokit({ auth: process.env.OB_TOKEN, baseUrl: `${BASE}/api/v3`, userAgent: "octokit-rest.js/22.0.1" });
let fails = 0;
async function check(name, fn) {
  try {
    const why = await fn();
    if (why) throw new Error(why);
    console.log(`ok ${name}`);
  } catch (e) {
    fails++;
    console.log(`FAIL ${name}: ${String(e.status ?? "")} ${String(e.message).slice(0, 300)}`);
  }
}
await check("meta", async () => ((await o.rest.meta.get()).data.installed_version ? null : "no installed_version"));
await check("users.getAuthenticated", async () => ((await o.rest.users.getAuthenticated()).data.login === owner ? null : "login"));
await check("repos.get", async () => ((await o.rest.repos.get({ owner, repo })).data.full_name === `${owner}/${repo}` ? null : "full_name"));
await check("repos.listBranches", async () => ((await o.rest.repos.listBranches({ owner, repo })).data.length ? null : "no branch"));
await check("repos.getContent", async () => ((await o.rest.repos.getContent({ owner, repo, path: "a" })).data.type === "file" ? null : "not a file"));
// F372: a branch, the README, a directory, and a file written, updated and deleted through contents.
await check("repos.getBranch", async () => ((await o.rest.repos.getBranch({ owner, repo, branch: "main" })).data.commit.sha ? null : "sha"));
// gh.sh pushed `README.md` to main before this oracle runs.
await check("repos.getReadme", async () => ((await o.rest.repos.getReadme({ owner, repo })).data.path === "README.md" ? null : "path"));
await check("repos.getContent of the root", async () => (Array.isArray((await o.rest.repos.getContent({ owner, repo, path: "" })).data) ? null : "not a list"));
await check("repos.createOrUpdateFileContents, update and deleteFile", async () => {
  const path = "octokit/f.txt";
  const made = await o.rest.repos.createOrUpdateFileContents({ owner, repo, path, message: "add", content: Buffer.from("one\n").toString("base64") });
  if (made.status !== 201) return `create ${made.status}`;
  const got = await o.rest.repos.getContent({ owner, repo, path });
  if (Buffer.from(got.data.content, "base64").toString() !== "one\n") return "content";
  const upd = await o.rest.repos.createOrUpdateFileContents({ owner, repo, path, message: "update", content: Buffer.from("two\n").toString("base64"), sha: got.data.sha });
  if (upd.status !== 200) return `update ${upd.status}`;
  await o.rest.repos.deleteFile({ owner, repo, path, message: "rm", sha: upd.data.content.sha });
  try { await o.rest.repos.getContent({ owner, repo, path }); return "still there"; } catch (e) { return e.status === 404 ? null : `status ${e.status}`; }
});
const made = [];
await check("issues.create x35", async () => {
  for (let i = 0; i < 35; i++) made.push((await o.rest.issues.create({ owner, repo, title: `octokit ${i}` })).data.number);
});
await check("paginate issues.listForRepo", async () => {
  const all = await o.paginate(o.rest.issues.listForRepo, { owner, repo, state: "all", per_page: 10 });
  const got = new Set(all.map((i) => i.number));
  return made.every((n) => got.has(n)) ? null : `paginate saw ${all.length}, missing ${made.filter((n) => !got.has(n))}`;
});
await check("issues.createComment and listComments", async () => {
  await o.rest.issues.createComment({ owner, repo, issue_number: made[0], body: "from octokit" });
  const c = await o.rest.issues.listComments({ owner, repo, issue_number: made[0] });
  return c.data.some((x) => x.body === "from octokit") ? null : "comment not listed";
});
await check("issues.update closed", async () =>
  ((await o.rest.issues.update({ owner, repo, issue_number: made[1], state: "closed" })).data.state === "closed" ? null : "state"));
await check("issues.createLabel and addLabels", async () => {
  await o.rest.issues.createLabel({ owner, repo, name: "octo", color: "0e8a16" });
  const l = await o.rest.issues.addLabels({ owner, repo, issue_number: made[2], labels: ["octo"] });
  return l.data.some((x) => x.name === "octo") ? null : "label";
});
await check("pulls.list", async () => (Array.isArray((await o.rest.pulls.list({ owner, repo, state: "all" })).data) ? null : "not a list"));
await check("repos.listReleases", async () => (Array.isArray((await o.rest.repos.listReleases({ owner, repo })).data) ? null : "not a list"));
await check("paginate repos.listForUser", async () => {
  const all = await o.paginate(o.rest.repos.listForUser, { username: owner, per_page: 1 });
  const got = all.map((r) => r.name).join();
  return got === "bf16,main" ? null : `listed ${got}`;
});
await check("git.getRef", async () => ((await o.rest.git.getRef({ owner, repo, ref: "heads/main" })).data.object.sha ? null : "sha"));
// GHES disables rate limits by default and then answers `GET /rate_limit` 404 "Rate limiting is not enabled." [doc:
// GHES 3.22, "Rate limits for the REST API"], which Octokit raises.
await check("rateLimit.get: 404 as GHES with limits off", async () => {
  try { await o.rest.rateLimit.get(); return "answered"; } catch (e) { return e.status === 404 ? null : `status ${e.status}`; }
});
await check("graphql viewer", async () => ((await o.graphql("{ viewer { login } }")).viewer.login === owner ? null : "viewer"));
await check("404 for a missing issue", async () => {
  try { await o.rest.issues.get({ owner, repo, issue_number: 999999 }); return "answered"; } catch (e) { return e.status === 404 ? null : `status ${e.status}`; }
});
console.log(`fails: ${fails}`);
process.exit(fails ? 1 : 0);
