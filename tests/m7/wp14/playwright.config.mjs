// BF-86's SAML row (`saml.spec.mjs`; tests/m7/results/m7-wp14-saml-row-plan.md). SAML_EDGE the edge as the browser
// names it, SAML_INSECURE=1 only for localrun.sh's self-signed mock IdP and front, SAML_HOST_RULES (local only) maps
// the edge's host name to that front.
import { defineConfig } from "@playwright/test";

// Local only: the mapped host goes straight to the front, not through the orb's HTTPS_PROXY, which Chromium reads.
const args = process.env.SAML_HOST_RULES
  ? [`--host-resolver-rules=${process.env.SAML_HOST_RULES}`, "--no-proxy-server"] : [];

export default defineConfig({
  testDir: ".",
  outputDir: `${process.env.SAML_DIR ?? "/tmp"}/test-results`,
  // SPEC=scim runs BF-86's SCIM row (`scim.spec.mjs`); the default is the SAML row's.
  testMatch: process.env.SPEC === "scim" ? /scim\.spec\.mjs/ : /saml\.spec\.mjs/,
  timeout: 180_000,
  expect: { timeout: 30_000 },
  workers: 1,
  fullyParallel: false,
  reporter: [["list"]],
  use: {
    actionTimeout: 30_000,
    baseURL: process.env.SAML_EDGE,
    ignoreHTTPSErrors: process.env.SAML_INSECURE === "1",
    viewport: { width: 1280, height: 800 },
    launchOptions: { executablePath: process.env.CHROMIUM ?? "/usr/sbin/chromium", args },
  },
});
