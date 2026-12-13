import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { planTask } from "../tools/sdd/task-route.js";

const features = fileURLToPath(new URL("../docs/features", import.meta.url));

function git(repo, ...args) {
  return execFileSync("git", ["-C", repo, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
}

function commit(repo) {
  git(repo, "add", ".");
  git(repo, "-c", "user.name=Task fixture", "-c", "user.email=fixture@example.invalid",
    "-c", "commit.gpgsign=false", "commit", "-m", "Populate local test fixture");
}

function createWorkspace(t) {
  const workspace = mkdtempSync(path.join(os.tmpdir(), "olympus-route-"));
  t.after(() => rmSync(workspace, { recursive: true, force: true }));
  for (const repo of ["olympus", "infrastructure-helios", "constant-learning"]) {
    const folder = path.join(workspace, repo);
    mkdirSync(folder);
    git(folder, "init");
    git(folder, "remote", "add", "origin", `https://github.com/HeliosPersonal/${repo}.git`);
    writeFileSync(path.join(folder, "fixture.txt"), repo);
    if (repo === "olympus") cpSync(features, path.join(folder, "docs/features"), { recursive: true });
    commit(folder);
  }
  return { workspace, catalog: path.join(workspace, "olympus") };
}

test("every planning card has a scope, pinned base and repository route", (t) => {
  const settings = createWorkspace(t);
  let count = 0;
  for (const feature of readdirSync(features)) {
    const manifest = JSON.parse(readFileSync(path.join(features, feature, "tasks.json"), "utf8"));
    for (const task of manifest.tasks) {
      const result = planTask({ ...settings, feature, id: task.id });
      assert.match(result.baseRevision, /^[a-f0-9]{40}$/);
      assert.ok(result.writePaths.length);
      assert.equal(result.verifiedWorktree, null);
      if (task.layer === "migration") {
        assert.equal(result.stagedInputs.length, 2);
        assert.ok(result.writePaths.includes("migrations/"));
      }
      if (result.execution === "fixture-only") assert.ok(result.verification.length > 0);
      else assert.deepEqual(result.verification, []);
      count++;
    }
  }
  assert.ok(count >= 61);
  const production = planTask({ ...settings, feature: "production-promotion", id: "T8" });
  assert.equal(production.execution, "owner-gated-production");
  const stage = planTask({ ...settings, feature: "helios-delivery", id: "T8" });
  assert.equal(stage.execution, "owner-gated-staging");
  const migration = { ...settings, feature: "openobserve-migration" };
  assert.equal(planTask({ ...migration, id: "T2" }).repository, "helios");
  assert.equal(planTask({ ...migration, id: "T4" }).execution, "owner-gated-staging");
  assert.equal(planTask({ ...migration, id: "T5" }).execution, "owner-gated-production");
  const draft = { ...settings, feature: "operations-metrics", id: "T1" };
  assert.equal(planTask(draft).execution, "planning-only");
  assert.throws(() => planTask({ ...draft, checkout: settings.catalog }), /Planning-only/);
});

test("workspace route verifies canonical origins and the isolated worktree before editing", (t) => {
  const settings = createWorkspace(t);
  const inputs = { ...settings, feature: "helios-delivery", id: "T4" };
  const expected = planTask(inputs);
  assert.equal(expected.repository, "constant-learning");
  assert.ok(expected.verification.some(([command, subcommand]) => command === "dotnet" && subcommand === "test"));
  assert.equal(planTask({ ...settings, feature: "production-promotion", id: "T5" }).repository, "constant-learning");
  assert.equal(planTask({ ...settings, feature: "helios-delivery", id: "T3" }).repository, "helios");
  assert.throws(() => planTask({ ...inputs, checkout: settings.catalog }), /separate linked worktree/);
  assert.throws(() => planTask({ ...inputs, checkout: expected.sourceCheckout }), /separate linked worktree/);

  const worktree = path.join(settings.workspace, "task-worktree");
  git(expected.sourceCheckout, "worktree", "add", "--detach", worktree, expected.baseRevision);
  const pinned = { ...inputs, base: expected.baseRevision, checkout: worktree };
  assert.equal(planTask(pinned).verifiedWorktree, realpathSync(worktree));

  // The main checkout may advance independently after the task has been assigned.
  writeFileSync(path.join(expected.sourceCheckout, "progress.txt"), "new root HEAD");
  commit(expected.sourceCheckout);
  assert.throws(() => planTask({ ...inputs, checkout: worktree }), /pinned base revision/);
  assert.equal(planTask(pinned).baseRevision, expected.baseRevision);

  writeFileSync(path.join(worktree, "changes.txt"), "existing changes");
  assert.throws(() => planTask(pinned), /existing changes/);
  git(expected.sourceCheckout, "remote", "set-url", "origin", "https://github.com/somewhere-else/constant-learning");
  assert.throws(() => planTask(pinned), /origin does not match/);
});

test("task checkout verification rejects a committed scope path pointing outside the worktree", (t) => {
  const settings = createWorkspace(t);
  const repo = path.join(settings.workspace, "infrastructure-helios");
  const outside = path.join(settings.workspace, "outside");
  mkdirSync(outside);
  symlinkSync(outside, path.join(repo, "terraform"));
  commit(repo);
  const worktree = path.join(settings.workspace, "outside-worktree");
  git(repo, "worktree", "add", "--detach", worktree);
  assert.throws(() => planTask({ ...settings, feature: "helios-delivery", id: "T3", checkout: worktree }), /Path hint leaves the task worktree/);
});
