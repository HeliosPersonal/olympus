// The task and run routes behind the New task dialog and the Task screen.
import { apiPost, cancelTask, sourceRevision } from "../../api/client.ts";

const QUEUE_PRIORITY = { high: 1, normal: 3, low: 5 };
export const queuePriority = (name) => QUEUE_PRIORITY[name] ?? 3;
export const priorityName = (value) => (value < 3 ? "high" : value > 3 ? "low" : "normal");

const microsOf = (usd) => (usd == null ? null : Math.round(usd * 1e6));
const saveBudget = (client, projectId, taskId, usd) => {
  const path = `/api/v1/projects/${encodeURIComponent(projectId)}/tasks/${encodeURIComponent(taskId)}/budget`;
  return apiPost(client, path, { budget_usd_micros: microsOf(usd) });
};

/** The brief of the core, from the values of the New task dialog. */
export const briefOf = (values) => ({
  schema_version: 1,
  expected_result: values.brief,
  acceptance_criteria: values.criteria.split("\n").map((line) => line.trim()).filter(Boolean),
  notes: "Type: " + values.mode,
});

// `actions()` runs on every render, so what must outlive one is kept per client.
const memory = new WeakMap();
function memoryOf(client) {
  // `priorities`: the dialog's choice until the task is queued. `starts`: the key of an unanswered start.
  // `limited`: drafts whose limit the dialog saved, so that a retry can clear it.
  if (!memory.has(client))
    memory.set(client, { busy: false, priorities: new Map(), starts: new Map(), limited: new Set() });
  return memory.get(client);
}

export default {
  pages: ["task"],
  unavailable: null,
  can: ["createTask", "queueTask", "startTask", "cancelTask", "rerunFromStep", "setBudget"],
  /** Adds what the task controls need: the task as the core answers it, and the steps of its run. */
  async load(ctx, data) {
    for (const item of data.tasks) {
      item.core = ctx.raw.tasksByProject[item.project]?.find((view) => view.id === item.id) ?? item.core;
    }
    const task = data.tasks.find((item) => item.id === ctx.view.id);
    if (task?.runId) task.runDetail = await ctx.client.getRun(task.project, task.runId);
  },
  actions(ctx) {
    const { client } = ctx;
    const kept = memoryOf(client);
    // One write at a time; the screen is read again after every answer, also a refused one.
    const write = async (call) => {
      if (kept.busy) return false;
      kept.busy = true;
      ctx.fail("");
      try {
        await call();
        return true;
      } catch (err) {
        ctx.fail(err.message);
        return false;
      } finally {
        await ctx.reload();
        kept.busy = false;
      }
    };
    return {
      /**
       * Creates a draft, then saves its limit and brief. When the brief is refused the error carries the draft;
       * passing it back as `values.draft` retries the edit without a second create.
       */
      async createTask(projectId, values) {
        if (kept.busy) return null;
        kept.busy = true;
        try {
          let draft = values.draft ?? (await client.createTask(projectId, values.title));
          try {
            // The limit goes first: it leaves the revision alone, so a retry can repeat it.
            if (values.budget != null || kept.limited.has(draft.id)) {
              await saveBudget(client, projectId, draft.id, values.budget);
              kept.limited.add(draft.id);
            }
            await client.editTask(projectId, draft.id, {
              expected_revision: draft.revision,
              title: values.title,
              brief: briefOf(values),
            });
          } catch (err) {
            if (err.currentRevision) draft = { ...draft, revision: err.currentRevision };
            err.draft = draft;
            await ctx.reload();
            throw err;
          }
          kept.priorities.set(draft.id, values.priority);
          await ctx.reload();
          return draft.id;
        } finally {
          kept.busy = false;
        }
      },
      /** `usd` of `null` removes the limit. */
      setBudget(taskId, usd) {
        const [project] =
          Object.entries(ctx.raw.tasksByProject).find(([, list]) => list.some((view) => view.id === taskId)) ?? [];
        return write(() => saveBudget(client, project, taskId, usd));
      },
      chosenPriority: (taskId) => kept.priorities.get(taskId),
      /** Saves the two fields of the brief; its schema version and notes stay as they are. */
      editBrief: (task, { result, criteria, revision }) =>
        write(() => {
          const notes = task.core?.brief?.notes ?? "";
          const brief = { ...briefOf({ brief: result.trim(), criteria }), notes };
          brief.schema_version = task.core?.brief?.schema_version ?? brief.schema_version;
          return client.editTask(task.project, task.id, { expected_revision: revision, title: task.title, brief });
        }),
      queueTask: (task, priority) =>
        write(() => client.queueTask(task.project, task.id, { priority: queuePriority(priority) })),
      startTask: (task) =>
        write(async () => {
          // A retry after a lost answer repeats the key, so it cannot start a second run.
          const attempt = `${task.id}:${task.revision}`;
          try {
            let pending = kept.starts.get(attempt);
            if (!pending) {
              pending = { key: crypto.randomUUID(), revision: await sourceRevision(client, task.project) };
              kept.starts.set(attempt, pending);
            }
            const body = { expected_task_revision: task.revision, source_revision: pending.revision };
            await client.startTask(task.project, task.id, body, pending.key);
            kept.starts.delete(attempt);
          } catch (err) {
            // An answer from the core, unlike a lost one, ends the attempt.
            if (err.status) kept.starts.delete(attempt);
            throw err;
          }
        }),
      cancelTask: (task) => write(() => cancelTask(client, task.project, task.id)),
      rerunFromStep: (task, nodeKey) => write(() => client.rerunFromStep(task.project, task.runId, nodeKey)),
    };
  },
};
