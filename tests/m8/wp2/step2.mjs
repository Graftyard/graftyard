// M8-WP2 step 2's rows on graft-m4a (tests/m8/results/m8-wp2-hosted-plan.md, "Step 2"; the lead's GO of 2026-12-18,
// stop $3), driven by tests/m8/wp2/step2.sh after its site and edge days. Drives the test-faults edge as m3-admin and
// m3-member (~/.graft-m4a/m3/m3-tokens.txt) and the members through the tools edge. Each line appends JSON rows to
// <dir>/<line>.jsonl and prints one `VERDICT <line> PASS|FAIL <why>` line; it exits 1 on FAIL. No token is printed
// (`lib.mjs`'s `scan`).
//
//   node tests/m8/wp2/step2.mjs <line> <dir>
//
// Lines:
//   f161    a repository create right after the site day (the registry's first request on the new version): 201, and
//           its ms; the repository is the row's scratch `s2-<stamp>`, kept for the later lines
//   f158    two creates cut by `x-graft-kill` after `name` and after `repo_owner` (503 by design), then a GET of each
//           every 15 s up to 4 min: `Audit` alone finishes each (200 with a default branch); a create cut after
//           `name` must also have its `RepoOwner` (the GET resolves it)
//   idle    F162 and F128: for idle gaps of 20, 60 and 300 s on the scratch repository, every member's `/status`
//           (role, leader, term) at the end of the gap, then one no-retry anonymous read; each must be 200
//   cold    F302: three writes (an issue comment), each after 300 s with no request, timed end to end at the client,
//           with `server-timing`'s `resolve_guess` (1 isolate, 2 data center, 0 none), `token_guess`, `auth`,
//           `resolve` and `total`; and `x-graft-rate-isolate`. The line's figure is each write's client ms
//   f327    a fork of the scratch repository by m3-member; its 202 and a GET of it once ready kept as replies for
//           validate.py (`<dir>/replies/*.rest.json`)
//   g26     pushes `main`, `dev` and a tag, `PATCH default_branch=dev`, then a v0 `info/refs` and a v2
//           `ls-refs symrefs peel unborn` through the edge: both name `refs/heads/dev` as HEAD
//   r28     `/learners` on the scratch repository's leader with a read load past LEARNER_AT, then a load under it (no
//           learners), then past it again: the third config's learners carry a generation above the first's
//   r29     a second scratch repository deleted, its leader aborted, then 60 s with no request, then
//           `POST /admin/repos/{id}/purge {"early": true}`: 200 with members retired, and no `/campaign` sent by the row
//   f178    30 clones of the scratch repository, each a new connection; each clone's exit and ms (the edge's
//           `cacheRead`/`fivexx` lines are read by step2.sh from Workers Logs)
//   f138    a task created by m3-member (write on the scratch repository, named by no other row of it): its 201 reply,
//           a GET and the list name the requester's login `m3-member`, never `ghost`
//   cold10  F302 again (step 2b): COLD_WRITES (10) issue comments, each after WRITE_GAP_S (300) s with no request; before
//           each odd write's gap one `/_bed/terminate`, so its isolate is new, and none before an even one. Each write
//           is one curl with no retry of its own: per try, its DNS, connect, TLS and first-byte times; a try whose
//           connect fails is tried once more and the write is marked `retried` (left out of the figures). Server-timing
//           as `cold`, plus `resolve_guess_miss` and `token_guess_miss`. An isolate never seen before is `new`
//   r29b    R29 again with no member `/status` read between the abort and the purge: the purge is the group's first
//           request; afterwards each voter's `/elections` rows since the row began and its `/status`
//   f178b   F178's hosted check: one clone to fill the clone cache, then three clones each with `x-graft-cache-fail`
//           `manifest`, `entry` and `chain` (and the bed token), then one with none; each upload-pack POST's status,
//           `retry-after` and `x-graft-clone-cache`. Every answer is 200 or 503 with `Retry-After`, never a 500
//   clean   the row's repositories and fork deleted
import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { Git, api, leaderOf, log, sleep, statuses, tokens, voter, EDGE, member } from "../../am1/hosted/lib.mjs";

const [line, dir] = process.argv.slice(2);
if (!line || !dir) throw new Error("usage: step2.mjs <line> <dir>");
mkdirSync(`${dir}/replies`, { recursive: true, mode: 0o700 });
const admin = tokens.admin, memberTok = tokens.member;
const P = (f) => `${dir}/${f}`;
const ev = (v) => appendFileSync(P(`${line}.jsonl`), JSON.stringify({ at: new Date().toISOString(), ...v }) + "\n");
const S = existsSync(P("setup.json")) ? JSON.parse(readFileSync(P("setup.json"), "utf8")) : null;
const fails = [];
const check = (ok, what) => { ev({ check: what, ok }); if (!ok) fails.push(what); };
const verdict = () => {
  console.log(`VERDICT ${line} ${fails.length ? "FAIL" : "PASS"} ${fails.join("; ") || "all checks"}`);
  process.exit(fails.length ? 1 : 0);
};
const stamp = () => new Date().toISOString().slice(5, 16).replace(/[-:T]/g, "");
const timing = (h) => Object.fromEntries((h?.["server-timing"] ?? "").split(",").map((s) => s.trim()).filter(Boolean)
  .map((s) => { const [n, ...p] = s.split(";"); const d = p.find((x) => x.startsWith("dur=")); return [n, d ? Number(d.slice(4)) : null]; }));
const anon = async (path) => {
  const t = Date.now();
  const r = await fetch(`${EDGE}${path}`, { headers: { "user-agent": "graftyard-m8s2/1" }, signal: AbortSignal.timeout(60_000) })
    .then(async (r) => ({ status: r.status, body: r.status >= 400 ? (await r.text()).slice(0, 240) : (await r.arrayBuffer(), undefined),
      spread: r.headers.get("x-graft-spread") }), (e) => ({ status: null, body: String(e).slice(0, 120) }));
  return { ...r, ms: Date.now() - t };
};
const create = (name, extra = {}) => api("POST", "/api/v3/orgs/m3org/repos", admin, { name, private: false, auto_init: true }, extra);
const rest = (name, method, path, status, body) => writeFileSync(P(`replies/${name}.rest.json`), JSON.stringify({ method, path, status, body }));

if (line === "f161") {
  if (S) { log(`f161: already ${S.repo}`); process.exit(0); }
  const name = `s2-${stamp()}`;
  const r = await create(name);
  ev({ create: name, status: r.status, ms: r.ms, message: r.body?.message });
  check(r.status === 201, `the create right after the site day is 201 (${r.status} in ${r.ms} ms)`);
  if (r.status === 201) writeFileSync(P("setup.json"), JSON.stringify({ repo: r.body.full_name, name, id: r.body.id }));
  verdict();
} else if (line === "f158") {
  const cut = {};
  for (const k of ["name", "repo_owner"]) {
    const name = `s2k-${k.replace("_", "")}-${stamp()}`;
    const r = await create(name, { "x-graft-kill": k });
    ev({ cut: k, name, status: r.status, message: String(r.body?.message ?? r.body).slice(0, 160) });
    check(r.status === 503 && /stopped after/.test(JSON.stringify(r.body)), `the create cut after ${k} answers the kill's 503`);
    cut[k] = { name, t0: Date.now() };
  }
  writeFileSync(P("f158-cut.json"), JSON.stringify(cut));
  for (const [k, c] of Object.entries(cut)) {
    let last = null;
    for (const until = c.t0 + 240_000; Date.now() < until; ) {
      await sleep(15_000);
      last = await api("GET", `/api/v3/repos/m3org/${c.name}`, admin);
      if (last.status === 200 && last.body?.default_branch) break;
    }
    ev({ cut: k, name: c.name, finishedAfterMs: Date.now() - c.t0, status: last?.status, id: last?.body?.id,
      default_branch: last?.body?.default_branch ?? null, message: last?.status !== 200 ? String(last?.body?.message ?? "").slice(0, 160) : undefined });
    check(last?.status === 200 && !!last.body?.default_branch, `Audit finishes the create cut after ${k} (GET 200 with a default branch)`);
  }
  verdict();
} else if (line === "idle") {
  const chain = `repo:${S.id}`;
  for (const gap of [20, 60, 300]) {
    await sleep(gap * 1000);
    const st = (await statuses(chain)).map((s) => ({ site: s.site, role: s.role ?? null, leader: s.leader ?? null, term: s.term ?? null, error: s.error }));
    const r = await anon(`/api/v3/repos/${S.repo}`);
    ev({ gap, statuses: st, read: r });
    check(r.status === 200, `the no-retry read after ${gap} s idle is 200 (${r.status} in ${r.ms} ms)`);
  }
  verdict();
} else if (line === "cold") {
  // One issue to comment on, made before the first gap.
  const iss = await api("POST", `/api/v3/repos/${S.repo}/issues`, admin, { title: "F302 cold writes" });
  ev({ issue: iss.status, number: iss.body?.number });
  const n = Number(process.env.COLD_WRITES ?? 3), gap = Number(process.env.WRITE_GAP_S ?? 300);
  for (let i = 1; i <= n; i++) {
    await sleep(gap * 1000);
    const t = Date.now();
    const r = await api("POST", `/api/v3/repos/${S.repo}/issues/${iss.body.number}/comments`, admin, { body: `cold write ${i}` });
    const ms = Date.now() - t;
    const st = timing(r.headers);
    ev({ write: i, status: r.status, clientMs: ms, isolate: r.headers?.["x-graft-rate-isolate"] ?? null, colo: r.headers?.["x-graft-colo"] ?? null,
      resolve_guess: st.resolve_guess ?? null, token_guess: st.token_guess ?? null, auth: st.auth ?? null, resolve: st.resolve ?? null,
      total: st.total ?? null, timing: r.headers?.["server-timing"] ?? null, spread: r.headers?.["x-graft-spread"] ?? null });
    check(r.status === 201, `cold write ${i} answers 201 (${r.status} in ${ms} ms)`);
  }
  verdict();
} else if (line === "f327") {
  const f = await api("POST", `/api/v3/repos/${S.repo}/forks`, memberTok, { name: `${S.name}-fork` });
  ev({ fork: f.status, full_name: f.body?.full_name, ms: f.ms });
  check(f.status === 202, `the fork answers 202 (${f.status})`);
  if (f.status === 202) rest("f327-fork-202", "POST", "/repos/{owner}/{repo}/forks", 202, f.body);
  let g = null;
  for (let i = 0; i < 40; i++) {
    g = await api("GET", `/api/v3/repos/${f.body?.full_name}`, memberTok);
    if (g.status === 200 && g.body?.default_branch && g.body?.parent) break;
    await sleep(3000);
  }
  ev({ get: g?.status, parent: g?.body?.parent?.full_name, parent_clone_url: g?.body?.parent?.clone_url ?? null });
  check(g?.status === 200 && !!g.body?.parent?.clone_url, "the fork's GET names a full `parent` (clone_url)");
  if (g?.status === 200) rest("f327-fork-get", "GET", "/repos/{owner}/{repo}", 200, g.body);
  writeFileSync(P("f327.json"), JSON.stringify({ fork: f.body?.full_name }));
  verdict();
} else if (line === "g26") {
  const name = `${S.name}-g26`;
  const c = await create(name);
  check(c.status === 201, `the G26 repository's create is 201 (${c.status})`);
  if (c.status !== 201) verdict();
  const g = new Git(`m3org/${name}`).as(admin);
  check(g.clone().ok, "clone");
  g.run(["checkout", "-qb", "dev"]);
  writeFileSync(`${g.wt}/dev.txt`, "dev\n");
  g.run(["add", "-A"]); g.run(["commit", "-qm", "dev"]); g.run(["tag", "-a", "v1", "-m", "v1"]);
  const p = g.run(["push", "-q", "origin", "dev", "v1"]);
  ev({ push: p.ok, out: p.ok ? undefined : p.out.slice(0, 200) });
  check(p.ok, "push dev and a tag");
  const dev = g.run(["rev-parse", "dev"]).out.trim();
  const pa = await api("PATCH", `/api/v3/repos/m3org/${name}`, admin, { default_branch: "dev" });
  ev({ patch: pa.status, default_branch: pa.body?.default_branch });
  check(pa.status === 200 && pa.body?.default_branch === "dev", "PATCH default_branch=dev");
  await sleep(5000);
  const v0 = g.run(["-c", "protocol.version=0", "ls-remote", "--symref", g.url, "HEAD"], g.dir);
  const v2 = g.run(["-c", "protocol.version=2", "ls-remote", "--symref", g.url, "HEAD", "refs/tags/*"], g.dir);
  const head = (o) => (o.out.match(/^ref: (\S+)\tHEAD/m) ?? [])[1] ?? null;
  const sha = (o) => (o.out.match(/^([0-9a-f]{40})\tHEAD$/m) ?? [])[1] ?? null;
  ev({ dev, v0: { head: head(v0), sha: sha(v0), ok: v0.ok }, v2: { head: head(v2), sha: sha(v2), ok: v2.ok, peeled: /\^\{\}/.test(v2.out) } });
  check(head(v0) === "refs/heads/dev" && sha(v0) === dev, "v0 info/refs names dev as HEAD");
  check(head(v2) === "refs/heads/dev" && sha(v2) === dev, "v2 ls-refs (symrefs, peel) names dev as HEAD");
  writeFileSync(P("g26.json"), JSON.stringify({ repo: `m3org/${name}` }));
  verdict();
} else if (line === "r28") {
  const chain = `repo:${S.id}`;
  const learners = async (reads, what) => {
    for (const t0 = Date.now(); Date.now() - t0 < 120_000; ) {
      const lead = await leaderOf(chain);
      const p = await member(chain, lead, "/learners", { load: { reads } }, 120_000).catch((e) => ({ v: { error: String(e).slice(0, 160) } }));
      const v = p.v ?? {};
      if (!v.error && v.configIndex !== undefined) {
        await sleep(3000);
        const st = (await statuses(chain)).find((s) => s.role === "leader");
        const ls = st?.config?.config?.normal?.learners ?? [];
        const out = { what, configIndex: v.configIndex, learners: ls.map((l) => ({ site: l.site, slot: l.slot, generation: l.generation, doName: l.do_name })) };
        ev(out);
        return out;
      }
      ev({ what, retry: v.error ?? p.status });
      await sleep(5000);
    }
    return null;
  };
  const up = await learners([["enam", 1500]], "up");
  const none = await learners([["enam", 100]], "none");
  const again = await learners([["enam", 1500]], "again");
  const gen = (x) => Math.max(...(x?.learners ?? []).map((l) => l.generation ?? -1));
  check(!!up && up.learners.length > 0, "learners placed");
  check(!!none && none.learners.length === 0, "learners dropped to none");
  check(!!again && again.learners.length > 0 && gen(again) > gen(up), `the re-added learner is at a new generation (${gen(up)} then ${gen(again)})`);
  const reused = (again?.learners ?? []).filter((l) => (up?.learners ?? []).some((u) => u.doName === l.doName));
  check(reused.length === 0, "no re-added learner reuses a dropped learner's object name");
  verdict();
} else if (line === "r29") {
  const name = `${S.name}-r29`;
  const c = await create(name);
  check(c.status === 201, `the R29 repository's create is 201 (${c.status})`);
  if (c.status !== 201) verdict();
  const id = c.body.id, chain = `repo:${id}`;
  const d = await api("DELETE", `/api/v3/repos/m3org/${name}`, admin);
  ev({ delete: d.status });
  check(d.status === 204, "DELETE 204");
  await sleep(5000);
  const lead = await leaderOf(chain).catch(() => null);
  const ab = lead === null ? null : await voter(chain, lead, "/abort", {}, 15_000).then((r) => r.v ?? r, (e) => String(e).slice(0, 120));
  ev({ leader: lead, abort: ab });
  await sleep(60_000);
  // The quiet group, read once by member `/status` only (no edge request, no `/campaign`).
  const st = (await statuses(chain)).map((s) => ({ site: s.site, role: s.role ?? null, leader: s.leader ?? null, commit: s.commit ?? null, last: s.last ?? null }));
  ev({ before: st });
  let pr = await api("POST", `/api/graftyard/v1/admin/repos/${id}/purge`, admin, { early: true });
  ev({ purge: pr.status, body: pr.body });
  for (let i = 0; pr.status === 409 && i < 4; i++) {
    await sleep(15_000);
    pr = await api("POST", `/api/graftyard/v1/admin/repos/${id}/purge`, admin, { early: true });
    ev({ purge: pr.status, try: i + 2, body: pr.body });
  }
  check(pr.status === 200, `the purge of a leaderless quiet group passes with no /campaign (${pr.status})`);
  writeFileSync(P("r29.json"), JSON.stringify({ id, purge: pr.body }));
  verdict();
} else if (line === "f178") {
  const n = Number(process.env.CLONES ?? 30);
  let ok = 0;
  for (let i = 1; i <= n; i++) {
    const g = new Git(S.repo).as(admin);
    const t = Date.now();
    const r = g.clone();
    if (r.ok) ok++;
    ev({ clone: i, ok: r.ok, ms: Date.now() - t, err: r.ok ? undefined : r.out.split("\n").find((l) => /fatal|error/.test(l))?.slice(0, 200) });
  }
  check(ok === n, `${ok} of ${n} clones succeeded`);
  verdict();
} else if (line === "f138") {
  // m3-member gets write on the scratch repository, then creates a task; nothing else in it names m3-member.
  const pc = await api("PUT", `/api/v3/repos/${S.repo}/collaborators/m3-member`, admin, { permission: "push" });
  ev({ collaborator: pc.status });
  const perm = await api("GET", `/api/v3/repos/${S.repo}/collaborators/m3-member/permission`, admin);
  ev({ permission: perm.status, value: perm.body?.permission });
  const V1 = `/api/graftyard/v1/repos/${S.repo}`;
  const t = await api("POST", `${V1}/tasks`, memberTok, { prompt: "F138: who asked", summary: "f138" });
  ev({ create: t.status, id: t.body?.id, requester: t.body?.requester?.login ?? null, message: t.body?.message });
  check(t.status === 201, `m3-member's task create is 201 (${t.status} ${t.body?.message ?? ""})`);
  if (t.status === 201) {
    check(t.body?.requester?.login === "m3-member", `the create's reply names the requester (${t.body?.requester?.login})`);
    const g = await api("GET", `${V1}/tasks/${encodeURIComponent(t.body.id)}`, admin);
    ev({ get: g.status, requester: g.body?.requester?.login ?? null });
    check(g.body?.requester?.login === "m3-member", `a GET by another user names the requester (${g.body?.requester?.login})`);
    const l = await api("GET", `${V1}/tasks?per_page=100`, admin);
    const mine = (Array.isArray(l.body) ? l.body : l.body?.tasks ?? []).find((x) => x.id === t.body.id);
    ev({ list: l.status, requester: mine?.requester?.login ?? null });
    check(mine?.requester?.login === "m3-member", `the list names the requester (${mine?.requester?.login})`);
    const c = await api("POST", `${V1}/tasks/${encodeURIComponent(t.body.id)}/cancel`, admin);
    ev({ cancel: c.status });
  }
  verdict();
} else if (line === "cold10") {
  // The bed token and the admin token go to curl through 0600 files only (`-H @file`), never argv.
  const bed = readFileSync(`${process.env.HOME}/.graft-m4a/bed.token`, "utf8").trim();
  const tmp = execFileSync("mktemp", ["-d"]).toString().trim();
  writeFileSync(`${tmp}/auth`, `authorization: token ${admin}\naccept: application/vnd.github+json\ncontent-type: application/json\nuser-agent: graftyard-m8s2b/1\n`, { mode: 0o600 });
  writeFileSync(`${tmp}/bed`, `x-bed-token: ${bed}\n`, { mode: 0o600 });
  const W = "%{time_namelookup} %{time_connect} %{time_appconnect} %{time_starttransfer} %{time_total} %{http_code} %{num_connects}";
  const curl = (args) => {
    try {
      return { rc: 0, out: execFileSync("curl", ["-s", "--connect-timeout", "10", "-m", "120", "-w", W, ...args], { stdio: ["ignore", "pipe", "pipe"] }).toString() };
    } catch (e) {
      return { rc: e.status ?? -1, out: String(e.stdout ?? "") };
    }
  };
  const ms = (s) => Math.round(Number(s) * 1000);
  try {
    const iss = await api("POST", `/api/v3/repos/${S.repo}/issues`, admin, { title: "F302 cold writes, step 2b" });
    ev({ issue: iss.status, number: iss.body?.number });
    if (iss.status !== 201) { check(false, `the issue's create is 201 (${iss.status})`); verdict(); }
    const n = Number(process.env.COLD_WRITES ?? 10), gap = Number(process.env.WRITE_GAP_S ?? 300);
    const seen = new Set();
    for (let i = 1; i <= n; i++) {
      let terminated = null;
      if (i % 2 === 1) {
        const t = curl(["-o", "/dev/null", "-X", "POST", "-H", `@${tmp}/bed`, `${EDGE}/_bed/terminate`]);
        terminated = t.out.trim().split(" ")[5] ?? null;
      }
      await sleep(gap * 1000);
      writeFileSync(`${tmp}/body`, JSON.stringify({ body: `cold write ${i}` }));
      const tries = [];
      let r;
      for (let k = 0; k < 2; k++) {
        const t0 = Date.now();
        r = curl(["-o", `${tmp}/out`, "-D", `${tmp}/hdr`, "-X", "POST", "-H", `@${tmp}/auth`, "--data-binary", `@${tmp}/body`,
          `${EDGE}/api/v3/repos/${S.repo}/issues/${iss.body.number}/comments`]);
        const [dns, connect, tls, first, total, code, conns] = r.out.trim().split(" ");
        tries.push({ rc: r.rc, wallMs: Date.now() - t0, dnsMs: ms(dns), connectMs: ms(connect), tlsMs: ms(tls), firstByteMs: ms(first), totalMs: ms(total), code: Number(code), conns: Number(conns) });
        // Only a connect that failed is tried again (curl 6, 7 or 28 with no TLS done); anything else is the answer.
        if (!([6, 7, 28].includes(r.rc) && Number(tls) === 0)) break;
      }
      const h = Object.fromEntries((existsSync(`${tmp}/hdr`) ? readFileSync(`${tmp}/hdr`, "utf8") : "").split(/\r?\n/)
        .map((l) => l.match(/^([^:]+):\s*(.*)$/)).filter(Boolean).map((m) => [m[1].toLowerCase(), m[2]]));
      const st = timing(h);
      const isolate = h["x-graft-rate-isolate"] ?? null;
      const last = tries.at(-1);
      ev({ write: i, terminated, status: last.code, retried: tries.length > 1, tries, clientMs: last.totalMs, isolate,
        isolateNew: isolate !== null && !seen.has(isolate), colo: h["x-graft-colo"] ?? null, cfRay: h["cf-ray"] ?? null,
        resolve_guess: st.resolve_guess ?? null, resolve_guess_miss: st.resolve_guess_miss ?? null, token_guess: st.token_guess ?? null,
        token_guess_miss: st.token_guess_miss ?? null, auth: st.auth ?? null, resolve: st.resolve ?? null, total: st.total ?? null,
        timing: h["server-timing"] ?? null });
      if (isolate) seen.add(isolate);
      check(last.code === 201, `cold write ${i} answers 201 (${last.code} in ${last.totalMs} ms, ${tries.length} tries)`);
    }
  } finally {
    execFileSync("rm", ["-rf", tmp]);
  }
  verdict();
} else if (line === "r29b") {
  const t0 = Date.now();
  const name = `${S.name}-r29b`;
  const c = await create(name);
  check(c.status === 201, `the R29 repository's create is 201 (${c.status})`);
  if (c.status !== 201) verdict();
  const id = c.body.id, chain = `repo:${id}`;
  const d = await api("DELETE", `/api/v3/repos/m3org/${name}`, admin);
  ev({ delete: d.status });
  check(d.status === 204, "DELETE 204");
  await sleep(5000);
  const lead = await leaderOf(chain).catch(() => null);
  const ab = lead === null ? null : await voter(chain, lead, "/abort", {}, 15_000).then((r) => r.v ?? r, (e) => String(e).slice(0, 120));
  ev({ leader: lead, abort: ab, abortedAt: new Date().toISOString() });
  // No request of any kind to the group until the purge: no `/status`, no read, no `/campaign`.
  await sleep(60_000);
  const tp = Date.now();
  let pr = await api("POST", `/api/graftyard/v1/admin/repos/${id}/purge`, admin, { early: true });
  ev({ purge: pr.status, ms: Date.now() - tp, body: pr.body });
  for (let i = 0; pr.status === 409 && i < 4; i++) {
    await sleep(15_000);
    pr = await api("POST", `/api/graftyard/v1/admin/repos/${id}/purge`, admin, { early: true });
    ev({ purge: pr.status, try: i + 2, body: pr.body });
  }
  check(pr.status === 200, `the purge of a leaderless quiet group passes with no /campaign (${pr.status})`);
  // Afterwards: each voter's election rows since the row began (`host::Elect`; kind 6 `Asked` with peer 255 is a
  // `/campaign`), and its status. A purged member may answer neither.
  const sts = await statuses(chain).catch((e) => [{ error: String(e).slice(0, 120) }]);
  ev({ after: sts.map((s) => ({ site: s.site, role: s.role ?? null, leader: s.leader ?? null, term: s.term ?? null, commit: s.commit ?? null, error: s.error })) });
  for (const site of [0, 1, 2]) {
    const e = await voter(chain, site, `/elections?since=${t0}`, undefined, 15_000).then((r) => r.v?.rows ?? r.v, (x) => String(x).slice(0, 120));
    ev({ site, elections: e });
  }
  writeFileSync(P("r29b.json"), JSON.stringify({ id, abortedLeader: lead, purge: pr.body }));
  verdict();
} else if (line === "f178b") {
  const bed = readFileSync(`${process.env.HOME}/.graft-m4a/bed.token`, "utf8").trim();
  // Each upload-pack POST's answer, from git's curl trace (written 0600 in the clone's own temp dir, then removed).
  const posts = (trace) => {
    const out = [];
    let cur = null;
    for (const l of trace.split("\n")) {
      if (/=> Send header: POST \S*git-upload-pack/.test(l)) { cur = { status: null }; out.push(cur); continue; }
      const m = cur && l.match(/<= Recv header: (.*)$/);
      if (!m) continue;
      const hl = m[1].trim();
      const s = hl.match(/^HTTP\/[\d.]+ (\d+)/);
      if (s) cur.status = Number(s[1]);
      const kv = hl.match(/^(retry-after|x-graft-clone-cache|x-graft-compose):\s*(.*)$/i);
      if (kv) cur[kv[1].toLowerCase()] = kv[2];
    }
    return out;
  };
  const clone = (fail) => {
    const g = new Git(S.repo).as(admin);
    const trace = `${g.dir}/.trace`;
    const env = { GIT_TRACE_CURL: trace, GIT_TRACE_CURL_NO_DATA: "1", GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: "http.extraHeader",
      GIT_CONFIG_VALUE_0: fail ? `x-graft-cache-fail: ${fail}` : "x-graft-m8s2b: 1" };
    const saved = Object.fromEntries(Object.keys(env).map((k) => [k, process.env[k]]));
    Object.assign(process.env, env);
    if (fail) { process.env.GIT_CONFIG_COUNT = "2"; process.env.GIT_CONFIG_KEY_1 = "http.extraHeader"; process.env.GIT_CONFIG_VALUE_1 = `x-bed-token: ${bed}`; }
    const t = Date.now();
    const r = g.clone();
    const ms = Date.now() - t;
    for (const k of [...Object.keys(env), "GIT_CONFIG_KEY_1", "GIT_CONFIG_VALUE_1"]) { if (saved[k] === undefined) delete process.env[k]; else process.env[k] = saved[k]; }
    const p = existsSync(trace) ? posts(readFileSync(trace, "utf8")) : [];
    execFileSync("rm", ["-rf", g.dir]);
    const row = { fail, ok: r.ok, ms, posts: p, err: r.ok ? undefined : r.out.split("\n").find((l) => /fatal|error/.test(l))?.slice(0, 200) };
    ev(row);
    return row;
  };
  clone(null);
  await sleep(10_000);
  const warm = clone(null);
  check(warm.posts.some((p) => p["x-graft-clone-cache"] === "hit"), `the clone after the fill reads the cache (${warm.posts.map((p) => p["x-graft-clone-cache"]).join(",")})`);
  for (const fail of ["manifest", "entry", "chain"]) {
    const r = clone(fail);
    const bad = r.posts.filter((p) => !(p.status === 200 || (p.status === 503 && p["retry-after"])));
    check(r.posts.length > 0 && bad.length === 0, `a clone with the ${fail} read failed gets 200 or 503 with Retry-After, never a 500 (${r.posts.map((p) => `${p.status}${p["retry-after"] ? `/ra${p["retry-after"]}` : ""}`).join(",")})`);
  }
  const after = clone(null);
  check(after.ok, "a clone with no fault after them succeeds");
  verdict();
} else if (line === "clean") {
  const names = [S?.name, S && `${S.name}-g26`].filter(Boolean);
  const fork = existsSync(P("f327.json")) ? JSON.parse(readFileSync(P("f327.json"), "utf8")).fork : null;
  if (fork) ev({ delete: fork, status: (await api("DELETE", `/api/v3/repos/${fork}`, memberTok)).status });
  const cut = existsSync(P("f158-cut.json")) ? Object.values(JSON.parse(readFileSync(P("f158-cut.json"), "utf8"))).map((c) => c.name) : [];
  for (const n of [...cut, ...names.reverse()]) ev({ delete: `m3org/${n}`, status: (await api("DELETE", `/api/v3/repos/m3org/${n}`, admin)).status });
  console.log("VERDICT clean PASS deletes sent");
} else throw new Error(`unknown line ${line}`);
