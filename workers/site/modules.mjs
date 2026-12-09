// The Wrangler config keys every deploy tool sets so a script's modules upload byte for byte as its build wrote them
// (`decisions/DECISIONS.md`, "`install-release`"): with Wrangler's default bundling `index.js` is rewritten, so
// `graftyard install --release` could not compare a deployed module with the release folder's file. `no_bundle` takes
// `main` as it is, and `find_additional_modules` attaches every other module under `base_dir` the rules name, at its
// path relative to `base_dir`: the `worker-build` wasm and, for a site with SSH, `ssh.mjs` and the build's `index.js`.
export function unbundled(baseDir, esm = []) {
  return {
    no_bundle: true,
    find_additional_modules: true,
    base_dir: baseDir,
    rules: [
      ...(esm.length ? [{ type: "ESModule", globs: esm, fallthrough: false }] : []),
      { type: "CompiledWasm", globs: ["**/*.wasm"], fallthrough: false },
    ],
  };
}
