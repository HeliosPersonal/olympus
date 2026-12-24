import { defineConfig } from "@playwright/test";

const RUST_SPECS = /(poc-run|task-intake|run-graph|decision-inbox|telegram-binding|telegram-preferences)\.spec\.js/;
const useRust =
  process.env.OLYMPUS_E2E_RUST === "1" || process.argv.some((arg) => /(poc-run|task-intake|run-graph|decision-inbox|telegram-binding|telegram-preferences)\.spec/.test(arg));
// Workers do not see the CLI filter, so pass the decision on through the environment.
if (useRust) process.env.OLYMPUS_E2E_RUST = "1";
const AGENT_SPEC = /poc-agent-run\.spec\.js/;
const useAgent =
  process.env.OLYMPUS_E2E_AGENT === "1" || process.argv.some((arg) => /poc-agent-run\.spec/.test(arg));
if (useAgent) process.env.OLYMPUS_E2E_AGENT = "1";
const viewport = { width: 1440, height: 1000 };

const webServer = [
  {
    command: "npm run dev",
    url: "http://127.0.0.1:4173",
    reuseExistingServer: true,
  },
];
const projects = [{ name: "prototype", testIgnore: [RUST_SPECS, AGENT_SPEC] }];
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

// Never together with the Rust fixture: both use ports 4180 to 4182.
if (useAgent) {
  webServer.push({
    command: "node ../tests/fixtures/poc-agent-run/launch.mjs",
    url: "http://127.0.0.1:4181/ready",
    timeout: 240000,
    reuseExistingServer: false,
    // The launcher stops its processes itself, so that they remove what they wrote.
    gracefulShutdown: { signal: "SIGTERM", timeout: 60000 },
  });
  projects.push({
    name: "agent",
    testMatch: AGENT_SPEC,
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
