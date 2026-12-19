import { defineConfig } from "@playwright/test";

const RUST_SPECS = /(poc-run|task-intake|run-graph)\.spec\.js/;
const useRust =
  process.env.OLYMPUS_E2E_RUST === "1" || process.argv.some((arg) => /(poc-run|task-intake|run-graph)\.spec/.test(arg));
// Workers do not see the CLI filter, so pass the decision on through the environment.
if (useRust) process.env.OLYMPUS_E2E_RUST = "1";
const viewport = { width: 1440, height: 1000 };

const webServer = [
  {
    command: "npm run dev",
    url: "http://127.0.0.1:4173",
    reuseExistingServer: true,
  },
];
const projects = [{ name: "prototype", testIgnore: RUST_SPECS }];
if (useRust) {
  webServer.push({
    command: "node ../tests/fixtures/rust-api/launch.mjs",
    url: "http://127.0.0.1:4181/ready",
    timeout: 180000,
    reuseExistingServer: false,
  });
  projects.push({
    name: "rust",
    testMatch: RUST_SPECS,
    workers: 1,
    fullyParallel: false,
    use: { viewport },
  });
}

export default defineConfig({
  testDir: "./tests",
  use: {
    baseURL: "http://127.0.0.1:4173",
    channel: "chrome",
    viewport,
  },
  webServer,
  projects,
});
