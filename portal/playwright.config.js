import { defineConfig } from "@playwright/test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// The specs get their own database: a developer's .flux grows until the server is too slow for them.
// The web server and the workers inherit the variable, so only the runner creates and removes it.
if (!process.env.FLUX_DATA_DIR) {
  const dir = mkdtempSync(join(tmpdir(), "olympus-flux-"));
  process.env.FLUX_DATA_DIR = dir;
  // The runner stops the web server before it exits.
  process.on("exit", () => rmSync(dir, { recursive: true, force: true }));
}

const RUST_SPECS = /(poc-run|task-intake|run-graph|decision-inbox|telegram-binding|telegram-preferences|release-approval|telegram-approval|poc-release-lifecycle)\.spec\.js/;
const useRust =
  process.env.OLYMPUS_E2E_RUST === "1" || process.argv.some((arg) => /(poc-run|task-intake|run-graph|decision-inbox|telegram-binding|telegram-preferences|release-approval|telegram-approval|poc-release-lifecycle)\.spec/.test(arg));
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
    // A server that is already running keeps its own data directory.
    reuseExistingServer: false,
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
