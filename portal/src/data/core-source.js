// The Olympus core as a data source. Each screen has one slice in `core/`; a card edits only its own.
import { classify } from "../api/outcome.ts";
import projects from "./core/projects.js";
import tasks from "./core/tasks.js";
import taskRun from "./core/task-run.js";
import taskActions from "./core/task-actions.js";
import workflow from "./core/workflow.js";
import profiles from "./core/profiles.js";
import metrics from "./core/metrics.js";
import environments from "./core/environments.js";
import monitoring from "./core/monitoring.js";
import audit from "./core/audit.js";
import cluster from "./core/cluster.js";
import access from "./core/access.js";
import members from "./core/members.js";

// Load order; `access` is before `members`, which share a page.
const SLICES = [
  projects, tasks, taskRun, taskActions, workflow, profiles, metrics,
  environments, monitoring, audit, cluster, access, members,
];
/** Screens that always have something real to show. */
const SHELL = new Set(["overview", "board", "task", "projects"]);

const empty = () => ({ projects: [], tasks: [], audit: [], connections: {}, members: [], errors: {} });

export function createCoreSource(client) {
  let account = null,
    rev = 0,
    last = empty(),
    lastView = { page: "overview", id: null, projectId: null },
    lastRaw = { projects: [], tasksByProject: {} };

  return {
    kind: "core",
    initial: empty,
    async session() {
      try {
        const session = await client.session();
        if (session.state !== "member") return { state: "unclaimed", account: null, config: {} };
        const { id, display_name: name, role } = session.member;
        account = { id, name, role: role === "owner" ? "admin" : "reader", provider: "Keycloak" };
        return {
          state: "ready",
          account,
          config: { expiresAt: session.expires_at, authTime: session.auth_time },
        };
      } catch (err) {
        return { state: classify(err) === "unauthenticated" ? "signedOut" : "error", account: null, config: {} };
      }
    },
    async claim() {
      await client.claimOwner();
    },
    async logout() {
      try {
        await client.logout();
      } catch (err) {
        if (classify(err) !== "unauthenticated") throw err;
      }
      account = null;
    },
    async load(wanted) {
      let view = wanted;
      const mine = ++rev;
      const data = empty();
      const raw = { projects: [], tasksByProject: {} };
      const ctx = { client, view, raw, account, reload: async () => {} };
      for (const slice of SLICES) {
        const always = slice === projects || slice === tasks;
        if (!always && !slice.pages.includes(view.page)) continue;
        try {
          await slice.load(ctx, data);
        } catch (err) {
          if (classify(err) === "unauthenticated") throw err;
          data.errors[view.page] ??= err.message;
          // A failed poll keeps what the screen already showed.
          if (slice === projects) {
            data.projects = last.projects;
            raw.projects = lastRaw?.projects ?? [];
          }
          if (slice === tasks) data.tasks = last.tasks;
        }
        // The shell shows the first project when the one asked for is not there.
        if (slice === projects && !raw.projects.some((p) => p.id === view.projectId)) {
          view = { ...view, projectId: raw.projects[0]?.id ?? null };
          ctx.view = view;
        }
      }
      if (mine === rev) [last, lastRaw, lastView] = [data, raw, view];
      return { data, rev: mine };
    },
    actions(host) {
      const ctx = { client, view: lastView, raw: lastRaw, account: host.account, reload: host.reload, fail: host.fail };
      return Object.assign({}, ...SLICES.map((slice) => slice.actions(ctx)));
    },
    unavailable(page) {
      if (SHELL.has(page)) return null;
      return SLICES.find((slice) => slice.pages[0] === page)?.unavailable ?? null;
    },
    can: (action) => SLICES.some((slice) => slice.can.includes(action)),
  };
}
