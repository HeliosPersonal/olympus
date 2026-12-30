// The project's recorded events: the newest page on every poll, older ones when asked for.
import { apiGet } from "../../api/client.ts";

/** What was read of each project, per client, kept over a failed poll. */
const read = new WeakMap();

const known = (client) => {
  if (!read.has(client)) read.set(client, new Map());
  return read.get(client);
};
const path = (projectId, query = "") => `/api/v1/projects/${encodeURIComponent(projectId)}/events${query}`;

/** The newest page over what was read. Without a shared event there is a gap, so it starts over. */
function merged(last, page) {
  const fresh = new Set(page.events.map((e) => e.id));
  if (!last || !page.next_before || !last.events.some((e) => fresh.has(e.id))) return page;
  return {
    events: [...page.events, ...last.events.filter((e) => !fresh.has(e.id))],
    next_before: last.next_before,
  };
}

export default {
  pages: ["audit"],
  unavailable: null,
  can: [],
  async load({ client, view }, data) {
    const projectId = view.projectId;
    if (!projectId) return;
    const lists = known(client);
    try {
      const page = await apiGet(client, path(projectId));
      lists.set(projectId, merged(lists.get(projectId), page));
    } finally {
      if (lists.has(projectId)) data.events = { projectId, ...lists.get(projectId) };
    }
  },
  actions({ client, view, reload, fail }) {
    return {
      async olderEvents() {
        const lists = known(client),
          projectId = view.projectId,
          before = lists.get(projectId)?.next_before;
        if (!before) return;
        try {
          const page = await apiGet(client, path(projectId, "?before=" + encodeURIComponent(before)));
          const last = lists.get(projectId);
          // A second press, or a poll that started over, moved the cursor: this page is stale.
          if (last.next_before !== before) return;
          lists.set(projectId, { events: [...last.events, ...page.events], next_before: page.next_before });
          await reload();
        } catch (err) {
          fail(err.message);
        }
      },
    };
  },
};
