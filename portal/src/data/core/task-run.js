// The run of the task on screen: graph, step states, artifacts and attempts, in the demo's task shape.

const STATE = {
  pending: "waiting",
  ready: "waiting",
  cancelled: "waiting",
  running: "active",
  waiting: "waiting",
  succeeded: "done",
  failed: "failed",
  rejected: "failed",
  blocked: "failed",
};
/** Where an attempt left its step; an attempt that neither succeeded nor failed leaves it waiting. */
const FINISHED = { succeeded: "done", failed: "failed", abandoned: "failed" };

function runOf(client, project, { graph: definition, run, nodes }, attempts, artifacts) {
  const next = definition.edges.filter((e) => e.kind === "next");
  const graph = definition.nodes.map((n) => ({
    id: n.key,
    name: n.title,
    agent: n.role ?? (n.kind === "human" ? "human" : "release"),
    deps: next.filter((e) => e.to === n.key).map((e) => e.from),
  }));
  const steps = {};
  for (const def of definition.nodes) {
    const node = nodes.find((n) => n.node_key === def.key);
    const ids = new Set(node?.iterations.map((i) => i.step_id));
    steps[def.key] = {
      state: node?.state === "waiting" && def.kind === "human" ? "approval" : (STATE[node?.state] ?? "waiting"),
      attempt: node?.attempt_count ?? 0,
      files: artifacts
        .filter((a) => ids.has(a.step_id))
        .map((a) => ({
          id: a.id,
          name: a.name,
          href: client.artifactUrl(project, a.id),
          attempt: attempts.find((t) => t.id === a.attempt_id)?.attempt_no ?? null,
          size: a.size_bytes,
        })),
    };
  }
  const log = attempts
    .flatMap((a) => {
      const entry = (point, at, from, to, verb) => ({
        id: `${a.id}-${point}`,
        time: Date.parse(at),
        label: `Attempt ${a.attempt_no} ${verb}`,
        node: a.node_key,
        from,
        to,
        actor: a.worker_id,
        attempt: a.attempt_no,
      });
      const started = entry("start", a.started_at, "waiting", "active", "started");
      if (!a.finished_at) return [started];
      const to = FINISHED[a.status] ?? "waiting";
      return [started, { ...entry("finish", a.finished_at, "active", to, a.status), status: a.status }];
    })
    .sort((a, b) => a.time - b.time);
  return { graph, steps, log, version: run.workflow_revision };
}

/** The task whose run the screen draws: the routed one, or the one the overview follows. */
function routed(view, tasks) {
  if (view.page === "task") return tasks.find((t) => t.id === view.id);
  const own = tasks.filter((t) => t.project === view.projectId);
  return own.find((t) => t.status === "running") ?? own.find((t) => t.runId);
}

/** The last run read per client: a failed poll keeps what the screen already showed. */
const shown = new WeakMap();

export default {
  pages: ["task", "overview"],
  unavailable: null,
  can: [],
  async load({ client, view }, data) {
    const task = routed(view, data.tasks);
    if (!task?.runId) return;
    const { project, runId } = task;
    try {
      const [graph, attempts, artifacts] = await Promise.all([
        client.getRunGraph(project, runId),
        client.listAttempts(project, runId),
        client.listArtifacts(project, runId),
      ]);
      const run = runOf(client, project, graph.body, attempts, artifacts);
      shown.set(client, { runId, run });
      Object.assign(task, run);
    } catch (err) {
      const last = shown.get(client);
      if (last?.runId === runId) Object.assign(task, last.run);
      throw err;
    }
  },
  actions() {
    return {};
  },
};
