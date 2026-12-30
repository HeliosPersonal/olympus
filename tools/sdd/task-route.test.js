import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { nextTasks, planTask, taskBranch } from "./task-route.js";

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
      cpSync(fileURLToPath(new URL("../../docs/architecture-decisions.md", import.meta.url)), path.join(folder, "docs/architecture-decisions.md"));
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
    "rust-architecture": "platform-foundation/T6",
    "ci-pipeline": "rust-architecture/T6",
    "rust-core": "rust-architecture/T21",
    "constant-learning-poc": ["owner-channel/T7", "platform-foundation/T9"],
    // agent-delivery/T11 depends on constant-learning-poc/T5 (cross-package dep), so owner-channel cannot wait for it.
    "owner-channel": "agent-delivery/T10",
    // ARCH-54: the portal parity work waits for no other package; its cards name their own cross-package deps.
    "portal-parity": [],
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
  // Cross-package deps name an existing card, and package requires plus card deps form no cycle.
  const edges = new Map();
  const manifests = new Map();
  for (const { slug, requires } of queue.packages) {
    const manifest = JSON.parse(readFileSync(path.join(features, slug, "tasks.json"), "utf8"));
    manifests.set(slug, manifest);
    for (const task of manifest.tasks) {
      const needs = [...task.deps.map((dep) => (dep.includes("/") ? dep : `${slug}/${dep}`)), ...[requires].flat().filter(Boolean)];
      edges.set(`${slug}/${task.id}`, needs);
    }
  }
  for (const [card, needs] of edges) for (const need of needs) assert.ok(edges.has(need), `${card} needs unknown card ${need}`);
  const state = new Map();
  const visit = (card) => {
    assert.notEqual(state.get(card), "open", `dependency cycle through ${card}`);
    if (state.get(card) === "done") return;
    state.set(card, "open");
    edges.get(card).forEach(visit);
    state.set(card, "done");
  };
  [...edges.keys()].forEach(visit);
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
  assert.ok(rust.verification.some((command) => command.join(" ") === "cargo xtask arch"));
  const portal = planTask({ ...settings, feature: "rust-core", id: "T10" });
  assert.ok(portal.writePaths.includes("portal/src/main.jsx"));
  assert.ok(portal.writePaths.includes("portal/tests/poc-run.spec.js"));
  for (const command of [
    ["npm", "--prefix", "portal", "run", "build"],
    ["npm", "--prefix", "portal", "test"],
    ["npm", "--prefix", "portal", "run", "e2e", "--", "tests/poc-run.spec.js"],
  ]) assert.ok(portal.verification.some((candidate) => candidate.join(" ") === command.join(" ")), command.join(" "));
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

function frontmatter(file) {
  const block = readFileSync(file, "utf8").split("---")[1];
  return Object.fromEntries(block.trim().split("\n").map((line) => {
    const at = line.indexOf(": ");
    return [line.slice(0, at), JSON.parse(line.slice(at + 2))];
  }));
}

test("cards, manifests and trackers agree and every product requirement is traced", () => {
  const root = fileURLToPath(new URL("../..", import.meta.url));
  const traced = new Set();
  for (const { slug } of queue.packages) {
    const manifest = JSON.parse(readFileSync(path.join(features, slug, "tasks.json"), "utf8"));
    const tracker = readFileSync(path.join(features, slug, "tasks/tracker.md"), "utf8");
    for (const task of manifest.tasks) {
      const card = frontmatter(path.join(root, task.file));
      for (const key of ["id", "title", "status", "deps", "acs", "files_hint", "agents", "traces", "ready"]) {
        assert.deepEqual(card[key], task[key], `${slug}/${task.id} ${key}`);
      }
      const row = tracker.split("\n").find((line) => line.startsWith(`| ${task.id} |`));
      assert.ok(row?.includes(`| ${task.status} |`), `${slug}/${task.id} tracker status`);
      assert.ok(task.traces.length > 0, `${slug}/${task.id} traces`);
      assert.equal(typeof task.ready, "boolean", `${slug}/${task.id} ready`);
      if (task.ready) assert.ok(readFileSync(path.join(root, task.file), "utf8").includes("## Contract"), `${slug}/${task.id} ready without a contract`);
      for (const id of task.traces) {
        assert.match(id, /^(PR-\d{2}|PA-\d{2}|W0\d|ARCH-\d{2}a?)$/, `${slug}/${task.id} trace ${id}`);
        traced.add(id);
      }
    }
  }
  const required = [
    ...Array.from({ length: 13 }, (_, i) => `PR-${String(i + 1).padStart(2, "0")}`),
    ...Array.from({ length: 10 }, (_, i) => `PA-${String(i + 1).padStart(2, "0")}`),
  ];
  assert.deepEqual(required.filter((id) => !traced.has(id)), []);
});

test("next honors a dependency on a card of another package", (t) => {
  const { catalog } = createWorkspace(t);
  const settle = (done) => {
    for (const { slug } of queue.packages) {
      const file = path.join(catalog, `docs/features/${slug}/tasks.json`);
      const manifest = JSON.parse(readFileSync(file, "utf8"));
      for (const task of manifest.tasks) task.status = done.has(`${slug}/${task.id}`) ? "done" : "todo";
      writeFileSync(file, JSON.stringify(manifest));
    }
  };
  const doneBefore = new Set();
  for (const { slug } of queue.packages.filter(({ slug }) => !["agent-delivery", "constant-learning-poc", "portfolio-expansion"].includes(slug))) {
    for (const id of Object.keys(queue.packages.find((entry) => entry.slug === slug).routes)) doneBefore.add(`${slug}/${id}`);
  }
  for (let n = 1; n <= 10; n++) doneBefore.add(`agent-delivery/T${n}`);
  for (let n = 1; n <= 4; n++) doneBefore.add(`constant-learning-poc/T${n}`);
  settle(doneBefore);
  const waiting = nextTasks({ catalog });
  assert.equal(`${waiting.next.feature}/${waiting.next.id}`, "constant-learning-poc/T5");
  doneBefore.add("constant-learning-poc/T5");
  settle(doneBefore);
  const released = nextTasks({ catalog });
  assert.equal(`${released.next.feature}/${released.next.id}`, "agent-delivery/T11");
});

test("next selects the first ready agent card, resumes started work and leaves owner-gated cards to the owner", (t) => {
  const { catalog } = createWorkspace(t);
  // The fixture is a copy of the live manifests. Reset them so the expectations do not change as cards complete.
  for (const { slug } of queue.packages) {
    const manifestFile = path.join(catalog, "docs/features", slug, "tasks.json");
    const manifest = JSON.parse(readFileSync(manifestFile, "utf8"));
    for (const task of manifest.tasks) task.status = "todo";
    writeFileSync(manifestFile, JSON.stringify(manifest));
  }
  const first = nextTasks({ catalog });
  assert.equal(`${first.next.feature}/${first.next.id}`, "platform-foundation/T1");
  assert.equal(first.resume, false);
  assert.equal(typeof first.next.prepare, "boolean");
  assert.ok(first.next.agents.every(({ claude, codex }) => ["haiku", "sonnet"].includes(claude) && ["gpt-6-luna", "gpt-6.1-terra"].includes(codex)));

  const file = path.join(catalog, "docs/features/platform-foundation/tasks.json");
  const manifest = JSON.parse(readFileSync(file, "utf8"));
  for (const task of manifest.tasks.slice(0, 6)) task.status = "done";
  writeFileSync(file, JSON.stringify(manifest));
  const afterPhaseZeroFixtures = nextTasks({ catalog });
  // Rust architecture (ARCH-39) runs before the remaining Rust core cards, which wait for its last card.
  assert.equal(`${afterPhaseZeroFixtures.next.feature}/${afterPhaseZeroFixtures.next.id}`, "rust-architecture/T1");
  assert.deepEqual(afterPhaseZeroFixtures.waitingForOwner.map(({ id }) => id), ["T7"]);

  const architectureFile = path.join(catalog, "docs/features/rust-architecture/tasks.json");
  const architecture = JSON.parse(readFileSync(architectureFile, "utf8"));
  for (const task of architecture.tasks.slice(0, -1)) task.status = "done";
  writeFileSync(architectureFile, JSON.stringify(architecture));
  const lastCard = nextTasks({ catalog });
  assert.equal(`${lastCard.next.feature}/${lastCard.next.id}`, `rust-architecture/${architecture.tasks.at(-1).id}`);
  for (const task of architecture.tasks) task.status = "done";
  writeFileSync(architectureFile, JSON.stringify(architecture));
  const ciFile = path.join(catalog, "docs/features/ci-pipeline/tasks.json");
  const ci = JSON.parse(readFileSync(ciFile, "utf8"));
  for (const task of ci.tasks) task.status = "done";
  writeFileSync(ciFile, JSON.stringify(ci));
  const afterArchitecture = nextTasks({ catalog });
  assert.equal(`${afterArchitecture.next.feature}/${afterArchitecture.next.id}`, "rust-core/T1");

  const record = path.join(catalog, "docs/architecture-decisions.md");
  writeFileSync(record, `${readFileSync(record, "utf8")}\n| ARCH-99 | Fixture question | rust-core/T1 |\n`);
  assert.ok(nextTasks({ catalog }).decisionsDue.includes("ARCH-99"));

  git(catalog, "branch", "task/rust-core-t1");
  const resumed = nextTasks({ catalog });
  assert.equal(resumed.resume, true);
  assert.equal(resumed.next.id, "T1");
});
