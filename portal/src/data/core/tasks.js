const STATUS = {
  draft: "backlog",
  backlog: "backlog",
  running: "running",
  blocked: "blocked",
  ready_for_release: "approval",
  done: "done",
};

const task = (view) => {
  const micros = view.cost_usd_micros;
  return {
    id: view.id,
    key: view.task_key,
    project: view.project_id,
    title: view.title,
    status: STATUS[view.state],
    priority: view.priority,
    revision: view.revision,
    runId: view.latest_run?.id ?? null,
    brief: view.brief?.expected_result ?? "",
    criteria: (view.brief?.acceptance_criteria ?? []).join("\n"),
    budget: view.budget_usd_micros == null ? null : view.budget_usd_micros / 1e6,
    cost: micros == null ? null : micros / 1e6,
    log: [],
    steps: {},
  };
};

export default {
  pages: ["board", "overview", "task"],
  unavailable: null,
  can: [],
  async load(ctx, data) {
    const lists = await Promise.all(ctx.raw.projects.map((p) => ctx.client.listTasks(p.id)));
    ctx.raw.projects.forEach((p, i) => (ctx.raw.tasksByProject[p.id] = lists[i]));
    // A cancelled task is off the board.
    data.tasks = lists.flat().filter((view) => STATUS[view.state]).map(task);
  },
  actions() {
    return {};
  },
};
