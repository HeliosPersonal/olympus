// The incidents release observation recorded for the selected project.
import { ApiError, apiGet } from "../../api/client.ts";

/** What the last good read of each project answered, kept over a failed poll. */
const read = new WeakMap();

export default {
  pages: ["monitor"],
  unavailable: null,
  can: [],
  async load({ client, view }, data) {
    const projectId = view.projectId;
    if (!projectId) return;
    if (!read.has(client)) read.set(client, new Map());
    const known = read.get(client);
    try {
      const { incidents } = await apiGet(client, `/api/v1/projects/${encodeURIComponent(projectId)}/incidents`);
      known.set(projectId, incidents);
    } finally {
      if (known.has(projectId)) data.incidents = { projectId, list: known.get(projectId) };
    }
    // The opened incident also shows what the core stored for its observation.
    const opened = data.incidents.list.find((incident) => incident.id === view.id);
    if (!opened) return;
    const run = `/api/v1/projects/${encodeURIComponent(projectId)}/runs/${encodeURIComponent(opened.run_id)}`;
    try {
      data.incidents.observation = (await apiGet(client, run + "/observation")).observation;
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 404)) throw err;
    }
  },
  actions() {
    return {};
  },
};
