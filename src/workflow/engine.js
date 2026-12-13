import { projectScenarios, taskScenarios } from "../fixtures/development-seed.js";
import { simulateInvocation } from "./runners.js";
export const stages = [
  ["brief", "Аналіз", "analyst", []],
  ["build", "Розробка", "dev", ["brief"]],
  ["test", "UI-тести", "qa", ["brief"]],
  ["review", "Oracle", "oracle", ["build", "test"]],
  ["stage", "Staging", "release", ["review"]],
  ["prod", "Production", "human", ["stage"]],
].map(([id, name, agent, deps]) => ({ id, name, agent, deps }));
export function applicationGraph({ staging }) {
  const graph = structuredClone(stages);
  if (staging) return graph;
  const production = graph.find((node) => node.id === "prod");
  production.deps = graph.find((node) => node.id === "stage").deps;
  return graph.filter((node) => node.id !== "stage");
}
export const profiles = {
  analyst: { name: "Бізнес-аналітик", model: "Sonnet" },
  dev: { name: "Розробник", model: "Sonnet" },
  qa: { name: "Тестувальник", model: "Haiku" },
  oracle: { name: "Oracle · RAG", model: "Sonnet" },
  release: { name: "Release runner", model: "CI" },
  human: { name: "Власник", model: "Вручну" },
};
const copy = structuredClone;
export function validate(graph) {
  const final = [...graph].reverse().find((node) => node.environment) ||
    graph.find((node) => node.id === "prod");
  if (!final) throw Error("The workflow needs a final deployment environment.");
  if (graph.some((node) => node.environment === "production" && (node.id !== "prod" || node.agent !== "human"))) {
    throw Error("Production requires manual approval.");
  }
  if (graph.some((n) => !n.name.trim()))
    throw Error("Кожному блоку потрібна назва.");
  const known = new Set(),
    pending = [...graph];
  while (pending.length) {
    const i = pending.findIndex(
      (n) => !known.has(n.id) && n.deps.every((d) => known.has(d)),
    );
    if (i < 0) throw Error("Граф містить цикл або невідому залежність.");
    known.add(pending.splice(i, 1)[0].id);
  }
  const upstream = new Set();
  function visit(id) {
    if (upstream.has(id)) return;
    upstream.add(id);
    graph.find((n) => n.id === id).deps.forEach(visit);
  }
  visit(final.id);
  if (upstream.size !== graph.length)
    throw Error("Every block must lead to the final deployment environment.");
}
export function event(t, label, node, usage = {}) {
  t.log.push({
    id: crypto.randomUUID(),
    time: Date.now(),
    label,
    node,
    from:
      t.log.findLast((e) => e.node === node)?.to ||
      (node ? "waiting" : "backlog"),
    to: node ? t.steps[node]?.state : t.status,
    actor: node
      ? t.profiles?.[t.graph?.find((n) => n.id === node)?.agent]?.name
      : "Workflow runtime",

    ...usage,
  });
}
export function createTask(id, title, project) {
  return {
    id,
    title,
    project,
    status: "backlog",
    log: [],
    steps: {},
    budget: 2,
  };
}
export function start(t, p) {
  validate(p.graph);
  t.graph = copy(p.graph);
  t.profiles = copy(p.profiles);
  t.version = p.version;
  t.steps = Object.fromEntries(
    t.graph.map((n) => [n.id, { state: "waiting", attempt: 0, files: [] }]),
  );
  t.status = "running";
  event(t, "Запуск workflow v" + p.version);
  ready(t);
}
function ready(t) {
  for (const n of t.graph) {
    const s = t.steps[n.id];
    if (
      s.state === "waiting" &&
      n.deps.every((d) => t.steps[d].state === "done")
    ) {
      s.state = n.id === "prod" ? "approval" : "active";
      s.attempt++;
      event(
        t,
        s.state === "approval"
          ? "Очікує погодження production"
          : "Початок спроби " + s.attempt,
        n.id,
      );
    }
  }
  const states = Object.values(t.steps).map((s) => s.state);
  t.status = states.every((s) => s === "done")
    ? "done"
    : states.includes("failed") || states.includes("question")
      ? "blocked"
      : states.includes("approval")
        ? "approval"
        : "running";
}
export function totals(t) {
  return t.log.reduce(
    (a, e) => ({
      cost: a.cost + (e.cost || 0),
      tokens: a.tokens + (e.tokens || 0),
      seconds: a.seconds + (e.seconds || 0),
    }),
    { cost: 0, tokens: 0, seconds: 0 },
  );
}
export function act(t, id, action) {
  const s = t.steps[id],
    n = t.graph.find((n) => n.id === id);
  if (!s) return;
  if (action === "question" && s.state === "active") {
    s.state = "question";
    event(t, "Потрібне уточнення критеріїв від власника", id);
  } else if (action === "retry" && s.state === "failed") {
    s.state = "active";
    s.attempt++;
    event(t, "Відновлено з " + (s.files.at(-1)?.name || "початку блоку"), id);
  } else if (action === "approve" && id === "prod" && s.state === "approval") {
    s.state = "done";
    event(t, "Власник погодив production · реліз перевірено", id);
  } else if (
    s.state === "active" &&
    ["finish", "fail", "rework"].includes(action)
  ) {
    if (
      action === "rework" &&
      (id !== "review" || !t.graph.some((n) => n.id === "build"))
    )
      return;
    const { runner, adapter, model, tokens, cost } = simulateInvocation(
      t.profiles[n.agent],
      n,
    );
    if (totals(t).cost + cost > t.budget) {
      s.state = "failed";
      event(t, "Зупинка до виклику · вичерпано бюджет", id);
      ready(t);
      return;
    }
    const artifact = {
      name: id + "-r" + (s.files.length + 1),
      text:
        {
          brief: "Критерії приймання та узгоджений обсяг",
          build: "Знімок робочої копії та diff",
          test: "Звіт сценаріїв інтерфейсу",
          review: "Висновок перевірки критеріїв",
          stage: "Результат rollout і smoke-тесту",
        }[id] || (n.environment ? "Deployment and smoke test evidence · " + n.environment : "Результат блоку"),
    };
    artifact.text += " · " + t.title;
    artifact.parent = s.files.at(-1)?.name;
    artifact.inputs = n.deps
      .map((d) => t.steps[d].files.at(-1)?.name)
      .filter(Boolean);
    artifact.attempt = s.attempt;
    s.files.push(artifact);
    event(
      t,
      action === "fail"
        ? "Воркер перервано · checkpoint збережено"
        : action === "rework"
          ? "Oracle повернув зміни розробнику"
          : "Артефакт збережено",
      id,
      {
        to:
          action === "fail"
            ? "failed"
            : action === "rework"
              ? "waiting"
              : "done",
        tokens,
        cost,
        seconds: 30 + id.length * 7,
        model,
        runner,
        adapter,
        artifact: artifact.name,
        attempt: s.attempt,
      },
    );
    s.state = action === "fail" ? "failed" : "done";
    if (action === "rework") {
      const invalid = new Set(["build"]);
      for (let i = 0; i < t.graph.length; i++)
        for (const node of t.graph)
          if (node.deps.some((d) => invalid.has(d))) invalid.add(node.id);
      for (const key of invalid) t.steps[key].state = "waiting";
    }
  } else return;
  ready(t);
}
const seedVersion = 3;

function scenarioProject({ engineering, verification, ...description }) {
  const roleProfiles = copy(profiles);
  roleProfiles.analyst.prompt =
    "Define observable acceptance examples for " +
    description.name +
    ". Ask for a decision when the brief leaves user behavior ambiguous.";
  Object.assign(roleProfiles.dev, {
    runner: "codex",
    model: "gpt-5-codex",
    prompt: engineering,
  });
  roleProfiles.qa.prompt = verification;
  roleProfiles.oracle.prompt =
    "Review the diff, test evidence and acceptance examples together. Return concrete gaps to the originating block.";
  const graph = copy(stages);
  if (description.id === "helios") {
    const names = {
      brief: "Change scope",
      build: "Terraform change",
      test: "Validate configuration",
      review: "Plan review",
      stage: "Saved plan",
      prod: "Apply approved plan",
    };
    for (const n of graph) n.name = names[n.id];
  }
  if (description.id === "learning")
    graph.find((n) => n.id === "test").name = "Learner journey tests";
  return { ...copy(description), graph, profiles: roleProfiles };
}

function scenarioTask(project, scenario, now) {
  const {
    id,
    title,
    mode,
    priority,
    budget,
    brief,
    criteria,
    run = [],
    age,
  } = scenario;
  const task = {
    ...createTask(id, title, project.id),
    mode,
    priority,
    budget,
    brief,
    criteria,
    createdAt: now - age * 60000,
  };
  let clock = task.createdAt;
  event(task, "Task created", undefined, {
    actor: "Workspace owner",
    from: "new",
    to: "backlog",
    time: clock,
  });
  if (!run.length) return task;
  const starts = {};
  function stamp(since) {
    for (const entry of task.log.slice(since)) {
      entry.time = clock;
      if (entry.to === "active") starts[entry.node] = clock;
    }
  }
  clock += 5 * 60000;
  start(task, project);
  stamp(1);
  for (const [node, tokens, seconds, evidence, action = "finish"] of run) {
    const since = task.log.length;
    clock =
      action === "approve"
        ? clock + 17 * 60000
        : Math.max(clock + 1000, starts[node] + seconds * 1000);
    act(task, node, action);
    stamp(since);
    const record = task.log.slice(since).find((e) => e.artifact);
    if (record) {
      record.tokens = tokens;
      record.seconds = seconds;
      record.cost = tokens * (record.model === "Haiku" ? 0.000003 : 0.000012);
      task.steps[node].files.at(-1).text = evidence;
    }
  }
  return task;
}

export function seed(now = Date.now()) {
  const projects = projectScenarios.map(scenarioProject);
  const tasks = taskScenarios.map((spec) =>
    scenarioTask(
      projects.find((p) => p.id === spec.project),
      spec,
      now,
    ),
  );
  return { projects, tasks, demoSeedVersion: seedVersion };
}

// The original seed contained seven bare cards and three active snapshots.
// Compare against their generated starting state so a user's later execution,
// edits or custom profile snapshots cannot be mistaken for untouched demo data.
const originalCards = new Set([
  "OVF-128",
  "OVF-127",
  "OVF-126",
  "OVF-125",
  "OVF-124",
  "CL-18",
  "HEL-7",
]);
function legacyTask(sample) {
  const old = createTask(sample.id, sample.title, sample.project);
  const actions = {
    "OVF-128": [["brief", "finish"]],
    "OVF-127": [
      ["brief", "finish"],
      ["build", "fail"],
    ],
    "OVF-126": ["brief", "build", "test", "review", "stage"].map((id) => [
      id,
      "finish",
    ]),
  }[old.id];
  if (actions) {
    start(old, { graph: stages, profiles, version: 1 });
    for (const [id, action] of actions) act(old, id, action);
  }
  return old;
}
function isOriginalTask(task, original) {
  if (Object.keys(task).some((key) => !(key in original))) return false;
  const comparable = (t) => ({
    ...t,
    log: t.log.map(({ id, time, ...fields }) => fields),
  });
  return (
    JSON.stringify(comparable(task)) === JSON.stringify(comparable(original))
  );
}

export function upgradeDevelopmentSeed(workspace) {
  if (workspace.demoSeedVersion >= seedVersion) return false;
  const sample = seed();
  const projects = new Set();
  for (const project of workspace.projects) {
    const example = sample.projects.find((p) => p.id === project.id);
    if (!example) continue;
    projects.add(project.id);
    for (const key of ["description", "delivery", "repository", "resources"])
      project[key] ??= example[key];
    if (
      project.version === 1 &&
      JSON.stringify(project.graph) === JSON.stringify(stages) &&
      JSON.stringify(project.profiles) === JSON.stringify(profiles)
    ) {
      Object.assign(project, {
        graph: example.graph,
        profiles: example.profiles,
        version: example.version,
      });
    }
  }
  for (const example of sample.tasks) {
    if (!projects.has(example.project)) continue;
    const existing = workspace.tasks.find((t) => t.id === example.id);
    if (!existing) {
      workspace.tasks.push(example);
      continue;
    }
    if (
      !originalCards.has(existing.id) ||
      existing.project !== example.project ||
      existing.title !== example.title
    )
      continue;
    if (isOriginalTask(existing, legacyTask(example))) {
      // Created is the only new event before the legacy sequence.
      for (const [i, entry] of existing.log.entries())
        example.log[i + 1].id = entry.id;
      Object.assign(existing, example);
    } else if (!existing.brief && !existing.criteria && !existing.mode) {
      for (const key of ["brief", "criteria", "mode", "priority"])
        existing[key] ??= example[key];
    }
  }
  workspace.demoSeedVersion = seedVersion;
  return true;
}

export function answer(t, id, value) {
  if (t.steps[id]?.state !== "question" || !value.trim()) return;
  t.steps[id].state = "active";
  event(t, "Відповідь власника · " + value.trim(), id);
  ready(t);
}
