// Recorded usage of the project's finished agent attempts: Metrics, the Overview spend and the
// metrics of a task. A token count or price nobody recorded is counted as unknown, never as zero.
import { apiGet } from "../../api/client.ts";

/** The period chosen on the Metrics screen, per client. */
const chosen = new WeakMap();
/** What the last good read of each project and period answered, kept over a failed poll. */
const read = new WeakMap();

const group = () => ({ attempts: 0, retries: 0, seconds: 0, cost: 0, unknownCost: 0, tokens: 0, unknownTokens: 0 });

function add(into, attempt) {
  into.attempts++;
  into.retries += Number(attempt.attempt_no > 1);
  into.seconds += Math.max(0, Math.round((Date.parse(attempt.finished_at) - Date.parse(attempt.started_at)) / 1000));
  if (attempt.estimate_usd_micros == null) into.unknownCost++;
  else into.cost += attempt.estimate_usd_micros / 1e6;
  if (attempt.input_tokens == null || attempt.output_tokens == null) into.unknownTokens++;
  else into.tokens += attempt.input_tokens + attempt.output_tokens;
}

/** Totals of the attempts, per role and model and per task, the costliest first. */
export function summarize(attempts) {
  const total = group(),
    roles = new Map(),
    runs = new Map();
  for (const attempt of attempts) {
    const key = JSON.stringify([attempt.role, attempt.model]);
    if (!roles.has(key)) roles.set(key, { key, role: attempt.role, model: attempt.model, ...group() });
    if (!runs.has(attempt.task_id)) runs.set(attempt.task_id, { taskId: attempt.task_id, ...group() });
    for (const into of [total, roles.get(key), runs.get(attempt.task_id)]) add(into, attempt);
  }
  const costliest = (map) => [...map.values()].sort((a, b) => b.cost - a.cost);
  return { total, roles: costliest(roles), runs: costliest(runs) };
}

export default {
  pages: ["metrics", "overview", "task"],
  unavailable: null,
  can: [],
  async load({ client, view }, data) {
    const projectId = view.projectId;
    if (!projectId) return;
    const period = chosen.get(client) ?? 7;
    // Only the Metrics screen has a period; the others count all history.
    const days = view.page === "metrics" ? period : 0;
    if (!read.has(client)) read.set(client, new Map());
    const known = read.get(client),
      key = projectId + "/" + days;
    try {
      const answer = await apiGet(client, `/api/v1/projects/${encodeURIComponent(projectId)}/usage?days=${days}`);
      known.set(key, { projectId, days, attempts: answer.attempts, truncated: answer.truncated });
    } finally {
      if (known.has(key)) data.usage = { ...known.get(key), chosen: period };
    }
  },
  actions({ client, reload }) {
    return {
      async setUsagePeriod(days) {
        chosen.set(client, days);
        await reload();
      },
    };
  },
};
