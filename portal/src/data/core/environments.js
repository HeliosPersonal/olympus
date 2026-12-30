// The project's release candidates, and the observation and rollback of the newest one per target.
import { ApiError, apiGet } from "../../api/client.ts";

/** What the last good read of each project answered, kept over a failed poll. */
const read = new WeakMap();

/** `field` of the answer; a 404 means there is none. */
async function optional(client, path, field) {
  try {
    return (await apiGet(client, path))[field];
  } catch (err) {
    if (err instanceof ApiError && err.status === 404) return null;
    throw err;
  }
}

async function releases(client, projectId) {
  const project = "/api/v1/projects/" + encodeURIComponent(projectId);
  const { candidates } = await apiGet(client, project + "/release-candidates");
  // Newest first, so the first of a target is its newest.
  const first = new Map();
  for (const candidate of candidates) if (!first.has(candidate.target)) first.set(candidate.target, candidate);
  const newest = Object.fromEntries(
    await Promise.all(
      [...first].map(async ([target, candidate]) => {
        const run = project + "/runs/" + encodeURIComponent(candidate.run_id);
        const [observation, rollback] = await Promise.all([
          optional(client, run + "/observation", "observation"),
          optional(client, run + "/rollback", "rollback"),
        ]);
        return [target, { observation, rollback }];
      }),
    ),
  );
  return { projectId, candidates, newest };
}

export default {
  pages: ["env"],
  unavailable: null,
  can: [],
  async load(ctx, data) {
    const { client } = ctx;
    const id = ctx.view.projectId;
    if (!id) return;
    if (!read.has(client)) read.set(client, new Map());
    const known = read.get(client);
    try {
      known.set(id, await releases(client, id));
    } finally {
      data.releases = known.get(id);
    }
  },
  actions() {
    return {};
  },
};
