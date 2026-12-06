import { defineConfig } from "@playwright/test";
import { origin, port } from "./browser/pages";

// The built dashboard, served as the control plane serves it, in Chromium. The API is answered
// from the fixtures inside each test, so nothing else needs to run.
export default defineConfig({
  testDir: "./browser",
  testMatch: "*.spec.ts",
  outputDir: "browser-results",
  // A test that fails is not run again on a person's machine, where a retry would hide a flake from
  // the one who can fix it. On CI it is run once more for the trace, and a test that then passes is a
  // flaky pass, which fails the run: a flake is a defect to find and not a result to accept.
  retries: process.env["CI"] ? 1 : 0,
  failOnFlakyTests: Boolean(process.env["CI"]),
  reporter: process.env["CI"] ? [["github"], ["list"]] : [["list"]],
  fullyParallel: true,
  use: { baseURL: origin, browserName: "chromium", trace: "retain-on-failure" },
  webServer: {
    command: `npm run build && npx vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    url: origin,
    // Never reuse a server that is already there: it may be another branch's build, and the tests would
    // pass or fail against the wrong dashboard. The command builds afresh, and a port in use is an error
    // that names it.
    reuseExistingServer: false,
    // Measured locally: the build takes under 1s and the preview server answers within a second, so
    // 120s is over a hundred times that, for a slow runner. Past it Playwright stops with an error
    // that names the server, and no test runs.
    timeout: 120_000,
  },
});
