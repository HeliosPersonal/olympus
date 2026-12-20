import { execFileSync } from "node:child_process";
import { readFileSync, realpathSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const repoDirs = {
  olympus: "olympus",
  helios: "infrastructure-helios",
  "constant-learning": "constant-learning",
};
const executionModes = new Set([
  "fixture-only", "metadata-only", "planning-only",
  "owner-gated-staging", "owner-gated-production",
]);
// Card roles prefer the fast tier. Balanced is the ceiling for every card.
export const modelTiers = {
  fast: { claude: "haiku", codex: "gpt-6-luna" },
  balanced: { claude: "sonnet", codex: "gpt-6.1-terra" },
};
export const rolesByExecution = {
  "fixture-only": ["test_author", "implementer", "reviewer"],
  "metadata-only": ["explorer", "reviewer"],
  "owner-gated-staging": ["operator", "reviewer"],
  "owner-gated-production": ["operator", "reviewer"],
  "planning-only": ["planner", "reviewer"],
};
export const taskStatuses = new Set(["todo", "in_progress", "blocked", "done"]);
const efforts = new Set(["low", "medium", "high"]);
const slugFormat = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const idFormat = /^T[1-9][0-9]*$/;

function git(checkout, ...args) {
  return execFileSync("git", ["-C", checkout, ...args], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
  }).trim();
}

function rootOf(checkout) {
  const full = realpathSync(checkout);
  if (realpathSync(git(full, "rev-parse", "--show-toplevel")) !== full) {
    throw new Error("Provide the root of the repository checkout.");
  }
  return full;
}

function readTask(catalog, feature, id) {
  if (!slugFormat.test(feature) || !idFormat.test(id)) {
    throw new Error("Expected a feature slug and task ID, for example platform-foundation T2.");
  }
  const queue = JSON.parse(readFileSync(path.join(catalog, "docs/implementation-queue.json"), "utf8"));
  const packageEntry = queue.packages.find((entry) => entry.slug === feature);
  const route = packageEntry?.routes[id];
  if (!route || !Object.hasOwn(repoDirs, route.repository) || !executionModes.has(route.execution)) {
    throw new Error("No active repository route registered for this task.");
  }
  const folder = `docs/features/${feature}`;
  const manifest = JSON.parse(readFileSync(path.join(catalog, folder, "tasks.json"), "utf8"));
  const task = manifest.tasks.find((candidate) => candidate.id === id);
  if (!task) throw new Error("Task does not exist in the manifest.");
  checkAgents(task, route.execution);
  if (!task.file.startsWith(folder + "/tasks/") || !repoPath(task.file)) {
    throw new Error("Task card must be inside the registered feature.");
  }
  if (!task.files_hint.length || !task.files_hint.every(repoPath)) {
    throw new Error("Task has an invalid repository-relative path hint.");
  }
  const taskFile = realpathSync(path.join(catalog, task.file));
  if (!isInside(catalog, taskFile)) throw new Error("Task card points outside the catalogue.");
  return { task, route, taskFile };
}

function checkAgents(task, execution) {
  const expected = rolesByExecution[execution];
  const roles = (task.agents ?? []).map(({ role }) => role);
  if (roles.join() !== expected.join()) throw new Error(`Task agents must be ${expected.join(", ")}.`);
  for (const { tier, effort } of task.agents) {
    if (!Object.hasOwn(modelTiers, tier) || !efforts.has(effort)) {
      throw new Error("Each task agent needs the fast or balanced tier and low, medium or high effort.");
    }
  }
}

export function resolveAgents(task) {
  return task.agents.map((agent) => ({ ...agent, ...modelTiers[agent.tier] }));
}

export function taskBranch(feature, id) {
  return `task/${feature}-${id.toLowerCase()}`;
}

function currentBranch(checkout) {
  try {
    return git(checkout, "symbolic-ref", "--short", "-q", "HEAD");
  } catch {
    return null;
  }
}

function repoPath(value) {
  if (typeof value !== "string" || !value || path.isAbsolute(value) || value.includes("\\") || value.includes("\0")) {
    return false;
  }
  return value.replace(/\/$/, "").split("/").every((part) => part && part !== ".." && part !== "." && part !== ".git" && !part.startsWith(".env"));
}

function isInside(root, target) {
  const rel = path.relative(root, target);
  return rel && !path.isAbsolute(rel) && rel !== ".." && !rel.startsWith(".." + path.sep);
}

function checkWritablePaths(worktree, writePaths) {
  for (const hint of writePaths) {
    // Check the deepest existing ancestor. New lines of work often start with absent paths.
    let current = path.join(worktree, hint);
    while (current !== worktree) {
      let resolved;
      try {
        resolved = realpathSync(current);
      } catch (error) {
        if (error.code !== "ENOENT") throw error;
        current = path.dirname(current);
        continue;
      }
      if (!isInside(worktree, resolved)) throw new Error(`Path hint leaves the task worktree: ${hint}`);
      break;
    }
  }
}

function verifyOrigin(checkout, repo) {
  const origin = git(checkout, "remote", "get-url", "origin");
  const match = /^(?:https:\/\/github\.com\/|git@(?:github\.com|github-personal):|ssh:\/\/git@github\.com\/)([^/]+)\/([^/]+?)(?:\.git)?\/?$/i.exec(origin);
  if (!match || match[1].toLowerCase() !== "heliospersonal" || match[2].toLowerCase() !== repoDirs[repo]) {
    throw new Error("Checkout origin does not match the routed HeliosPersonal repository.");
  }
}

function verificationFor(repo, task) {
  if (repo === "olympus") {
    const isRust = task.files_hint.some((hint) => hint === "Cargo.toml" || hint.startsWith("crates/") || hint === "migrations/");
    const isPortal = task.files_hint.some((hint) => hint.startsWith("portal/"));
    const commands = [];
    if (isRust) {
      commands.push(
        ["cargo", "fmt", "--all", "--", "--check"],
        ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
        ["cargo", "xtask", "arch"],
        ["cargo", "build", "--workspace"],
        ["cargo", "test", "--workspace"],
      );
    }
    if (!isRust || isPortal) commands.push(["npm", "--prefix", "portal", "run", "build"], ["npm", "--prefix", "portal", "test"]);
    const specs = task.files_hint
      .filter((file) => file.startsWith("portal/") && file.endsWith(".spec.js"))
      .map((file) => file.slice("portal/".length));
    if (specs.length) commands.push(["npm", "--prefix", "portal", "run", "e2e", "--", ...specs]);
    if (task.files_hint.includes("portal/tests/")) {
      commands.push(["npm", "--prefix", "portal", "run", "e2e"]);
    }
    return commands;
  }
  if (repo === "helios") {
    const commands = [["python3", "-m", "unittest", "discover", "-s", "tests/delivery", "-p", "test_*.py"]];
    if (task.files_hint.includes(".github/workflows/")) commands.unshift(["actionlint"]);
    if (task.files_hint.some((hint) => hint.startsWith("terraform/"))) {
      commands.unshift(
        ["terraform", "-chdir=terraform", "fmt", "-check"],
        ["terraform", "-chdir=terraform", "init", "-backend=false"],
        ["terraform", "-chdir=terraform", "validate"],
      );
    }
    return commands;
  }
  return [
    ["dotnet", "build", "ConstantLearning.slnx"],
    ["dotnet", "test", "ConstantLearning.Tests/ConstantLearning.Tests.csproj"],
    ["actionlint"],
    ["python3", "-m", "unittest", "discover", "-s", "tools/deployment", "-p", "test_*.py"],
  ];
}

const defaultCatalog = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

export function planTask({ feature, id, catalog = defaultCatalog, workspace = path.dirname(catalog), base, checkout }) {
  const catalogRoot = rootOf(catalog);
  const { task, route: { repository: repo, execution }, taskFile } = readTask(catalogRoot, feature, id);
  if (execution !== "fixture-only" && checkout) {
    throw new Error(`${execution} tasks cannot verify an execution worktree.`);
  }
  const sourceCheckout = rootOf(path.join(workspace, repoDirs[repo]));
  verifyOrigin(sourceCheckout, repo);
  const baseRevision = base ?? git(sourceCheckout, "rev-parse", "HEAD");
  if (!/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(baseRevision)) {
    throw new Error("Base revision must be a full Git commit hash.");
  }
  git(sourceCheckout, "cat-file", "-e", `${baseRevision}^{commit}`);

  // Staged SQL stays in the catalogue. The migration card promotes it under migrations/ later.
  const migrationPrefix = `docs/features/${feature}/migrations/`;
  const stagedInputs = task.files_hint.filter((hint) => hint.startsWith(migrationPrefix));
  const writePaths = task.files_hint.filter((hint) => !hint.startsWith(migrationPrefix));
  if (task.layer === "migration") {
    const up = stagedInputs.find((hint) => hint.endsWith(".up.sql"));
    if (stagedInputs.length !== 2 || !up || !stagedInputs.includes(up.replace(/\.up\.sql$/, ".down.sql"))) {
      throw new Error("Migration task requires both staged files.");
    }
    for (const hint of stagedInputs) {
      if (!isInside(catalogRoot, realpathSync(path.join(catalogRoot, hint)))) {
        throw new Error("A staged migration points outside the catalogue.");
      }
    }
    writePaths.push("migrations/");
  }

  // Every task works on its own branch: in the routed checkout, or in a linked worktree when tasks run in parallel.
  const branch = taskBranch(feature, id);
  let verifiedWorktree = null;
  if (checkout) {
    const candidate = rootOf(checkout);
    const commonDir = (root) => realpathSync(git(root, "rev-parse", "--path-format=absolute", "--git-common-dir"));
    if (commonDir(candidate) !== commonDir(sourceCheckout)) {
      throw new Error("Use the routed repository or one of its linked worktrees.");
    }
    if (currentBranch(candidate) !== branch) {
      throw new Error(`Task checkout must be on its own branch ${branch}.`);
    }
    if (git(candidate, "rev-parse", "HEAD") !== baseRevision) {
      throw new Error("Worktree HEAD does not match the pinned base revision.");
    }
    if (git(candidate, "status", "--short")) throw new Error("Task worktree has existing changes.");
    checkWritablePaths(candidate, writePaths);
    verifiedWorktree = candidate;
  }

  return {
    feature, taskId: id, taskFile, repository: repo, sourceCheckout, baseRevision,
    branch, agents: resolveAgents(task), verifiedWorktree, writePaths, stagedInputs: stagedInputs.map((hint) => path.join(catalogRoot, hint)),
    verification: execution === "fixture-only" ? verificationFor(repo, task) : [],
    execution,
  };
}

function openDecisionsFor(root, reference) {
  const record = readFileSync(path.join(root, "docs/architecture-decisions.md"), "utf8");
  const open = record.split("## Open decisions")[1] ?? "";
  return open.split("\n")
    .filter((line) => /^\| ARCH-/.test(line) && line.split("|").at(-2).includes(reference))
    .map((line) => line.split("|")[1].trim());
}

// Picks the card a session should work on: an unfinished agent card first, then the first ready one in queue order.
export function nextTasks({ catalog = defaultCatalog } = {}) {
  const root = rootOf(catalog);
  const queue = JSON.parse(readFileSync(path.join(root, "docs/implementation-queue.json"), "utf8"));
  const manifests = new Map(queue.packages.map(({ slug }) => [
    slug, JSON.parse(readFileSync(path.join(root, `docs/features/${slug}/tasks.json`), "utf8")),
  ]));
  const status = new Map();
  for (const [slug, manifest] of manifests) {
    for (const task of manifest.tasks) {
      if (!taskStatuses.has(task.status)) throw new Error(`Unknown status ${task.status} for ${slug}/${task.id}.`);
      status.set(`${slug}/${task.id}`, task.status);
    }
  }
  const done = (reference) => status.get(reference) === "done";
  // A task branch in the catalogue marks a started card even before its status change reaches main.
  const branches = new Set(git(root, "for-each-ref", "--format=%(refname:short)", "refs/heads", "refs/remotes")
    .split("\n").filter(Boolean).map((name) => name.replace(/^[^/]+\/(?=task\/)/, "")));
  const inProgress = [], blocked = [], ready = [];
  for (const { slug, requires, routes } of queue.packages) {
    const open = [requires].flat().filter(Boolean).every(done);
    for (const task of manifests.get(slug).tasks) {
      const view = {
        feature: slug, id: task.id, title: task.title, status: task.status, execution: routes[task.id].execution,
        branch: taskBranch(slug, task.id), card: task.file, agents: resolveAgents(task),
        prepare: task.ready !== true,
      };
      if (task.status === "in_progress" || (task.status === "todo" && branches.has(view.branch))) inProgress.push(view);
      else if (task.status === "blocked") blocked.push(view);
      // A dep is a card of this package, or `<package>/<id>` for a card of another package.
      else if (task.status === "todo" && open && task.deps.every((dep) => done(dep.includes("/") ? dep : `${slug}/${dep}`))) ready.push(view);
    }
  }
  const ownerGated = ({ execution }) => execution.startsWith("owner-gated");
  const agentWork = (task) => !ownerGated(task) && task.execution !== "planning-only";
  const active = inProgress.find(agentWork);
  const next = active ?? ready.find(agentWork) ?? null;
  return {
    next,
    // Open owner decisions that must be settled before this card starts.
    decisionsDue: next ? openDecisionsFor(root, `${next.feature}/${next.id}`) : [],
    resume: Boolean(active),
    waitingForOwner: [...inProgress, ...ready].filter(ownerGated),
    blocked,
    planningOnly: ready.filter(({ execution }) => execution === "planning-only"),
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const { positionals, values } = parseArgs({
      allowPositionals: true,
      options: {
        catalog: { type: "string" }, workspace: { type: "string" },
        base: { type: "string" }, checkout: { type: "string" },
      },
    });
    if (positionals.length === 1 && positionals[0] === "next") {
      console.log(JSON.stringify(nextTasks({ catalog: values.catalog }), null, 2));
    } else if (positionals.length === 2) {
      console.log(JSON.stringify(planTask({ feature: positionals[0], id: positionals[1], ...values }), null, 2));
    } else {
      throw new Error("Usage: node tools/sdd/task-route.js next | FEATURE TASK_ID [--workspace DIR] [--base SHA] [--checkout WORKTREE]");
    }
  } catch (error) {
    console.error(`SDD task route: ${error.message}`);
    process.exitCode = 1;
  }
}
