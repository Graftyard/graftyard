// Deploys each site's `<site>-front` script (`workers/groupfront`, `GroupFront`; `design/DESIGN.md`, Shape, the write
// path, `group-front`) for a test install: one script per bound site of `sites.json`, named `<site script>-front`,
// with its own `GroupFront` class and every bound site's `MEMBER_<n>` and `REGISTRY_<n>`, as the edge binds them, so a
// front reaches the group's members as the edge does. A new front script and the edge's `GROUPFRONT_<n>` bindings
// (`tests/m1/integ/deploy-edge.mjs --fronts`) are site-script-version changes, so they go out in a site day
// (`design/DESIGN.md`, "Install operations", Site day). Usage:
//   node workers/groupfront/deploy.mjs <sites.json> [--test-faults] [--var K=V ...]
// `--test-faults` builds `/front/abort` and the `frontBatch` lines in, and takes `--var FRONT_WINDOW_MS=<ms>`.
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { unbundled } from "../site/modules.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../..");
const [sitesPath, ...flags] = process.argv.slice(2);
if (!sitesPath) throw new Error("usage: deploy.mjs <sites.json> [--test-faults] [--var K=V ...]");
const sites = JSON.parse(readFileSync(sitesPath, "utf8")).filter((s) => !s.link?.https);
const tf = flags.includes("--test-faults");
const extra = Object.fromEntries(flags.flatMap((f, i) => flags[i - 1] === "--var" ? [f.split(/=(.*)/s).slice(0, 2)] : []));
if (Object.keys(extra).length && !tf) throw new Error("--var is for test installs (--test-faults)");

const out = join(here, "build");
execFileSync("worker-build", ["--release", "--out-dir", out, ...(tf ? ["--features", "test-faults"] : [])], { cwd: here, stdio: "inherit" });
const gen = join(here, ".gen");
mkdirSync(gen, { recursive: true });
const members = sites.flatMap((s) => [["MEMBER", "Member"], ["REGISTRY", "Registry"]]
  .map(([b, cls]) => ({ name: `${b}_${s.id}`, class_name: cls, script_name: s.script })));
for (const s of sites) {
  const name = `${s.script}-front`;
  const cfg = {
    name,
    main: join(out, "index.js"),
    ...unbundled(out),
    compatibility_date: "2026-10-01",
    workers_dev: false,
    preview_urls: false,
    durable_objects: { bindings: [{ name: "GROUPFRONT", class_name: "GroupFront" }, ...members] },
    migrations: [{ tag: "v1", new_sqlite_classes: ["GroupFront"] }],
    vars: { GRAFTYARD_SITES: JSON.stringify(sites), ...extra },
    observability: { enabled: true },
  };
  writeFileSync(join(gen, `${name}.jsonc`), JSON.stringify(cfg, null, 2));
  execFileSync("npx", ["--prefix", join(root, "tests/m0"), "wrangler", "deploy", "-c", `${name}.jsonc`], { cwd: gen, stdio: "inherit" });
}
