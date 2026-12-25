import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve } from "node:path";

const portal = resolve(import.meta.dirname, "..");
const script = `
  const { default: config } = await import("./playwright.config.js");
  const { existsSync } = await import("node:fs");
  const dir = process.env.FLUX_DATA_DIR;
  console.log(JSON.stringify({ dir, existed: existsSync(dir), servers: config.webServer }));
`;

// A child process: the config changes the environment and cleans up when its process exits.
function load(extra) {
  const env = { ...process.env, ...extra };
  if (!("FLUX_DATA_DIR" in extra)) delete env.FLUX_DATA_DIR;
  return JSON.parse(execFileSync(process.execPath, ["--input-type=module", "-e", script], { cwd: portal, env }));
}

test("test runs get a temporary data directory that is removed on exit", () => {
  const { dir, existed } = load({});
  assert.ok(dir.startsWith(resolve(tmpdir(), "olympus-flux-")), dir);
  assert.equal(existed, true);
  assert.equal(existsSync(dir), false);
});

test("a data directory set by the caller is used and kept", () => {
  const { dir } = load({ FLUX_DATA_DIR: portal });
  assert.equal(dir, portal);
  assert.equal(existsSync(portal), true);
});

test("a running server, which has its own data directory, is never reused", () => {
  const { servers } = load({ OLYMPUS_E2E_RUST: "1", OLYMPUS_E2E_AGENT: "1" });
  assert.deepEqual(
    servers.map((server) => server.reuseExistingServer),
    servers.map(() => false),
  );
});
