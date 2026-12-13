import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { createServer } from "node:http";
import { DatabaseSync } from "node:sqlite";
import { portalApi } from "../src/server/portal-api.js";
import { stages, profiles, createTask } from "../src/workflow/engine.js";

test("An existing browser workspace gets the demo update without losing its own work", async () => {
  const dir = mkdtempSync(tmpdir() + "/flux-upgrade-");
  const id = "a".repeat(48),
    project = {
      id: "overflow",
      name: "Overflow",
      version: 12,
      graph: structuredClone(stages),
      profiles: structuredClone(profiles),
    };
  project.profiles.dev.prompt = "Use my project guidelines";
  const previous = {
    projects: [project],
    tasks: [createTask("PERSONAL-1", "My unsent change", project.id)],
    connections: {
      GitHub: { active: false, endpoint: "my-org", ref: "ref://custom/git" },
    },
  };
  const db = new DatabaseSync(dir + "/workspace.sqlite");
  db.exec(
    "CREATE TABLE workspaces(id TEXT PRIMARY KEY, rev INTEGER, data TEXT)",
  );
  db.prepare("INSERT INTO workspaces VALUES(?,9,?)").run(
    "demo-" + id,
    JSON.stringify(previous),
  );
  let dispose;
  const middleware = portalApi({ FLUX_DATA_DIR: dir }, (fn) => (dispose = fn));
  const server = createServer((req, res) =>
    middleware(req, res, () => res.end()),
  );
  try {
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    const origin = "http://127.0.0.1:" + server.address().port;
    const signed = await fetch(origin + "/api/login", {
      method: "POST",
      headers: {
        origin,
        "content-type": "application/json",
        cookie: "gf_demo=" + id,
      },
      body: JSON.stringify({ user: "reader", pass: "flux-demo" }),
    });
    assert.equal(signed.status, 200);
    const cookie = signed.headers
      .getSetCookie()
      .map((s) => s.split(";")[0])
      .join("; ");
    const get = async () =>
      (await fetch(origin + "/api/workspace", { headers: { cookie } })).json();
    const first = await get(),
      second = await get();
    assert.ok(first.rev > 9);
    assert.equal(first.rev, second.rev);
    assert.deepEqual(
      first.data.tasks.find((t) => t.id === "PERSONAL-1"),
      previous.tasks[0],
    );
    assert.equal(
      first.data.projects.find((p) => p.id === "overflow").profiles.dev.prompt,
      project.profiles.dev.prompt,
    );
    assert.equal(first.data.connections.GitHub.active, false);
    assert.ok(
      first.data.tasks.some(
        (t) => t.project === "overflow" && t.id !== "PERSONAL-1",
      ),
    );
    assert.deepEqual(first.data, second.data);
  } finally {
    await new Promise((r) => server.close(r));
    dispose();
    db.close();
    rmSync(dir, { recursive: true, force: true });
  }
});
