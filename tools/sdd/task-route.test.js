import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { planTask, taskBranch } from "./task-route.js";

const features = fileURLToPath(new URL("../../docs/features", import.meta.url));
const queueFile = fileURLToPath(new URL("../../docs/implementation-queue.json", import.meta.url));
const queue = JSON.parse(readFileSync(queueFile, "utf8"));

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
    if (repo === "olympus") {
      cpSync(features, path.join(folder, "docs/features"), { recursive: true });
      cpSync(queueFile, path.join(folder, "docs/implementation-queue.json"));
    }
    commit(folder);
  }
  return { workspace, catalog: path.join(workspace, "olympus") };
}

test("every planning card has a scope, pinned base and repository route", (t) => {
  const settings = createWorkspace(t);
  let count = 0;
  const active = new Set(queue.packages.map(({ slug }) => slug));
  assert.equal(active.size, queue.packages.length);
  // Rust core needs only the fixture part of Phase 0. The live Phase 0 cards must finish before the PoC.
  const declared = {
    "rust-core": "platform-foundation/T6",
    "constant-learning-poc": ["owner-channel/T7", "platform-foundation/T9"],
  };
  const known = new Set();
  let prerequisite = null;
  for (const { slug: feature, routes, requires } of queue.packages) {
    assert.deepEqual(requires, declared[feature] ?? prerequisite);
    for (const reference of [requires].flat().filter(Boolean)) assert.ok(known.has(reference), reference);
    const manifest = JSON.parse(readFileSync(path.join(features, feature, "tasks.json"), "utf8"));
    assert.deepEqual(Object.keys(routes), manifest.tasks.map(({ id }) => id));
    for (const task of manifest.tasks) {
      const result = planTask({ ...settings, feature, id: task.id });
      assert.match(result.baseRevision, /^[a-f0-9]{40}$/);
      assert.equal(result.branch, taskBranch(feature, task.id));
      assert.match(result.branch, /^task\/[a-z0-9-]+-t[1-9][0-9]*$/);
      assert.ok(result.writePaths.length);
      assert.equal(result.verifiedWorktree, null);
      if (result.execution === "fixture-only") assert.ok(result.verification.length > 0);
      else {
        assert.deepEqual(result.verification, []);
        assert.throws(() => planTask({ ...settings, feature, id: task.id, checkout: settings.catalog }), /cannot verify an execution worktree/);
      }
      count++;
      known.add(`${feature}/${task.id}`);
    }
    prerequisite = `${feature}/${manifest.tasks.at(-1).id}`;
  }
  assert.ok(count >= 50);
  assert.deepEqual(readdirSync(features).sort(), [...active].sort());
  const retired = [
    "durable-execution", "environment-integrations", "helios-delivery", "incident-triage",
    "openobserve-migration", "operations-metrics", "production-promotion", "project-onboarding",
    "project-provisioning", "staging-evidence", "task-workspace", "workflow-authoring", "workspace-identity",
  ];
  for (const feature of retired) {
    assert.throws(() => planTask({ ...settings, feature, id: "T1" }), /No active repository route/);
  }
  const rust = planTask({ ...settings, feature: "rust-core", id: "T1" });
  assert.equal(rust.repository, "olympus");
  assert.ok(rust.verification.some(([command, subcommand]) => command === "cargo" && subcommand === "test"));
  const portal = planTask({ ...settings, feature: "rust-core", id: "T10" });
  assert.ok(portal.writePaths.includes("portal/src/main.jsx"));
  assert.ok(portal.writePaths.includes("portal/tests/poc-run.spec.js"));
  assert.deepEqual(portal.verification, [
    ["npm", "--prefix", "portal", "run", "build"],
    ["npm", "--prefix", "portal", "test"],
    ["npm", "--prefix", "portal", "run", "e2e", "--", "tests/poc-run.spec.js"],
  ]);
  const staging = planTask({ ...settings, feature: "platform-foundation", id: "T7" });
  assert.equal(staging.execution, "owner-gated-staging");
});

test("workspace route verifies canonical origins and the isolated worktree before editing", (t) => {
  const settings = createWorkspace(t);
  const inputs = { ...settings, feature: "constant-learning-poc", id: "T2" };
  const expected = planTask(inputs);
  assert.equal(expected.repository, "constant-learning");
  assert.ok(expected.verification.some(([command, subcommand]) => command === "dotnet" && subcommand === "test"));
  assert.equal(planTask({ ...settings, feature: "constant-learning-poc", id: "T3" }).repository, "constant-learning");
  assert.equal(planTask({ ...settings, feature: "platform-foundation", id: "T2" }).repository, "helios");
  assert.equal(expected.branch, "task/constant-learning-poc-t2");
  assert.throws(() => planTask({ ...inputs, checkout: settings.catalog }), /routed repository/);
  assert.throws(() => planTask({ ...inputs, checkout: expected.sourceCheckout }), /own branch task\/constant-learning-poc-t2/);

  const detached = path.join(settings.workspace, "detached-worktree");
  git(expected.sourceCheckout, "worktree", "add", "--detach", detached, expected.baseRevision);
  assert.throws(() => planTask({ ...inputs, checkout: detached }), /own branch/);
  const misnamed = path.join(settings.workspace, "misnamed-worktree");
  git(expected.sourceCheckout, "worktree", "add", "-b", "task/constant-learning-poc-t3", misnamed, expected.baseRevision);
  assert.throws(() => planTask({ ...inputs, checkout: misnamed }), /own branch/);

  // A sequential task may use its branch in the routed checkout itself.
  git(expected.sourceCheckout, "switch", "-c", expected.branch);
  assert.equal(planTask({ ...inputs, checkout: expected.sourceCheckout }).verifiedWorktree, expected.sourceCheckout);
  git(expected.sourceCheckout, "switch", "-");
  git(expected.sourceCheckout, "branch", "-D", expected.branch);

  // Parallel tasks use a linked worktree on the task branch.
  const worktree = path.join(settings.workspace, "task-worktree");
  git(expected.sourceCheckout, "worktree", "add", "-b", expected.branch, worktree, expected.baseRevision);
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
  git(repo, "worktree", "add", "-b", "task/platform-foundation-t2", worktree);
  assert.throws(() => planTask({ ...settings, feature: "platform-foundation", id: "T2", checkout: worktree }), /Path hint leaves the task worktree/);
});
