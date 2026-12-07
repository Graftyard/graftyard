// BF-62's drivers must not declare a local under a name they import: run 8's seed gate declared `let seed` in
// row.mjs's split block, which hid lib.mjs's `seed`, and 70% of the load posted to `/issues/NaN/comments` (404).
// `node --check` passes such code, so this reads each driver's declarations. run7.sh's `prep` runs it before any spend.
//   node --test tests/m7/wp4/shadow.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";

const dir = new URL(".", import.meta.url);
const imported = (src) => [...src.matchAll(/^import\s*\{([^}]*)\}\s*from/gm)]
  .flatMap((m) => m[1].split(",")).map((s) => s.trim().split(/\s+as\s+/).pop()).filter(Boolean);
// `let x`, `const x`, `var x`, each name of `let { a, b: x }` or `let [a, x]`, a function's name and its parameters.
function declared(src) {
  const out = [];
  for (const m of src.matchAll(/\b(?:let|const|var)\s+(?:([A-Za-z_$][\w$]*)|\{([^}]*)\}|\[([^\]]*)\])/g)) {
    if (m[1]) out.push(m[1]);
    for (const part of (m[2] ?? m[3] ?? "").split(",")) {
      const n = part.split(":").pop().split("=")[0].trim().replace(/^\.\.\./, "");
      if (/^[A-Za-z_$][\w$]*$/.test(n)) out.push(n);
    }
  }
  for (const m of src.matchAll(/\bfunction\s*([A-Za-z_$][\w$]*)?\s*\(([^)]*)\)|\(([^()]*)\)\s*=>|\b([A-Za-z_$][\w$]*)\s*=>/g)) {
    if (m[1]) out.push(m[1]);
    if (m[4]) out.push(m[4]);
    for (const p of (m[2] ?? m[3] ?? "").split(",")) {
      const n = p.split("=")[0].trim().replace(/^\.\.\./, "");
      if (/^[A-Za-z_$][\w$]*$/.test(n)) out.push(n);
    }
  }
  return out;
}

test("no driver redeclares a name it imports", () => {
  // The drivers here and in load/ (the Worker load client).
  const files = [...readdirSync(dir), ...readdirSync(new URL("load/", dir)).map((f) => `load/${f}`)]
    .filter((f) => f.endsWith(".mjs") && !f.endsWith(".test.mjs"));
  assert.ok(files.includes("row.mjs"));
  const found = files.flatMap((f) => {
    const src = readFileSync(new URL(f, dir), "utf8");
    const names = new Set(imported(src));
    return [...new Set(declared(src).filter((n) => names.has(n)))].map((n) => `${f}: ${n}`);
  });
  assert.deepEqual(found, []);
});
