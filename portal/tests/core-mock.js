// Mocks the Olympus core for production-mode specs (project `prototype`): `/api/session` is a 404 and only
// `/api/v1/**` answers. Later cards import this file and pass their own answers in `routes`.
export const MEMBER = {
  state: "member",
  member: { id: "m1", display_name: "Olha Owner", role: "owner" },
  csrf_token: "csrf",
  auth_time: "2026-01-01T00:00:00Z",
  expires_at: "2030-01-01T00:00:00Z",
};
export const PROJECTS = [{ id: "p1", slug: "constant-learning", name: "Constant Learning" }];
export const task = (n, over = {}) => ({
  id: `00000000-0000-0000-0000-${String(n).padStart(12, "0")}`,
  project_id: "p1",
  task_key: `CL-${n}`,
  revision: 1,
  title: `Task number ${n}`,
  brief: null,
  latest_run: null,
  state: "draft",
  queueable: true,
  priority: 3,
  queue_position: null,
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
  ...over,
});

const failure = (status, code) => ({ status, json: { error: { code, message: code } } });

/**
 * `routes` maps "METHOD /api/v1/path" to a `route.fulfill` argument or to a function of the Playwright route.
 * `session: null` means signed out. Returns what the page requested.
 */
export async function mockCore(page, { session = MEMBER, projects = PROJECTS, tasks = [], routes = {} } = {}) {
  const core = { session, requested: [], posts: [] };
  page.on("request", (request) => core.requested.push(new URL(request.url()).pathname));
  await page.addInitScript(() => {
    if (!localStorage.getItem("gf.locale")) localStorage.setItem("gf.locale", "en");
  });
  await page.route("**/api/session", (route) =>
    route.fulfill({ status: 404, contentType: "text/html", body: "<!doctype html><title>Not found</title>" }),
  );
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    const method = request.method();
    if (method === "POST") {
      core.posts.push({ path, csrf: (await request.allHeaders())["x-csrf-token"], body: request.postDataJSON() });
    }
    const own = routes[`${method} ${path}`];
    if (typeof own === "function") return own(route);
    if (own) return route.fulfill(own);
    if (path === "/api/v1/auth/session") {
      return route.fulfill(core.session ? { json: core.session } : failure(401, "unauthenticated"));
    }
    if (path === "/api/v1/auth/logout") {
      core.session = null;
      return route.fulfill({ status: 204 });
    }
    if (path === "/api/v1/projects") return route.fulfill({ json: { projects } });
    const list = path.match(/^\/api\/v1\/projects\/([^/]+)\/tasks$/);
    if (list && method === "GET") {
      return route.fulfill({ json: { tasks: tasks.filter((t) => t.project_id === list[1]) } });
    }
    if (/^\/api\/v1\/projects\/[^/]+\/usage$/.test(path)) {
      return route.fulfill({ json: { attempts: [], truncated: false } });
    }
    if (/^\/api\/v1\/projects\/[^/]+\/events$/.test(path)) {
      return route.fulfill({ json: { events: [], next_before: null } });
    }
    if (/^\/api\/v1\/projects\/[^/]+\/incidents$/.test(path)) {
      return route.fulfill({ json: { incidents: [] } });
    }
    if (/^\/api\/v1\/projects\/[^/]+\/release-targets$/.test(path) && method === "GET") {
      return route.fulfill({ json: { targets: [] } });
    }
    if (path === "/api/v1/integrations") return route.fulfill({ json: { integrations: [] } });
    if (path === "/api/v1/members" && method === "GET") return route.fulfill({ json: { members: [] } });
    if (path === "/api/v1/inbox") return route.fulfill({ json: { items: [], total: 0 } });
    if (path === "/api/v1/owner-channel/binding") {
      return route.fulfill({ json: { binding: null, channel: { state: "unknown", reason: null } } });
    }
    return route.fulfill(failure(404, "not_found"));
  });
  return core;
}
