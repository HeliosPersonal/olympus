import { test } from "node:test";
import assert from "node:assert/strict";
import { createClient, apiGet, apiPost } from "../src/api/client.ts";
import { detectSource } from "../src/data/source.js";
import { createCoreSource } from "../src/data/core-source.js";
import { MEMBER, PROJECTS, task } from "./core-mock.js";

const answer = (status, body) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

function core({ projects = PROJECTS, tasks = [], session = MEMBER, seen = [] } = {}) {
  const fetchImpl = async (path, init = {}) => {
    seen.push({ path, method: init.method ?? "GET", headers: init.headers, body: init.body });
    if (path === "/api/v1/auth/session") {
      return session ? answer(200, session) : answer(401, { error: { code: "unauthenticated", message: "no" } });
    }
    if (path === "/api/v1/projects") return answer(200, { projects });
    const list = path.match(/^\/api\/v1\/projects\/([^/]+)\/tasks$/);
    if (list) return answer(200, { tasks: tasks.filter((t) => t.project_id === list[1]) });
    if (path === "/api/v1/things") return answer(200, { ok: true });
    return answer(404, { error: { code: "not_found", message: "no" } });
  };
  return createCoreSource(createClient({ fetchImpl }));
}
const view = { page: "board", id: null, projectId: null };

test("detectSource picks core only when /api/session answers 404", async () => {
  assert.equal((await detectSource(async () => answer(404, {}))).kind, "core");
  assert.equal((await detectSource(async () => answer(200, {}))).kind, "demo");
  assert.equal((await detectSource(async () => answer(503, {}))).kind, "demo");
  const offline = async () => {
    throw new TypeError("offline");
  };
  assert.equal((await detectSource(offline)).kind, "demo");
});

test("task states map onto the demo board and cancelled tasks are left out", async () => {
  const states = ["draft", "backlog", "running", "blocked", "ready_for_release", "done", "cancelled"];
  const source = core({ tasks: states.map((state, i) => task(i + 1, { state })) });
  const { data } = await source.load(view);
  assert.deepEqual(
    data.tasks.map((t) => [t.key, t.status]),
    [
      ["CL-1", "backlog"],
      ["CL-2", "backlog"],
      ["CL-3", "running"],
      ["CL-4", "blocked"],
      ["CL-5", "approval"],
      ["CL-6", "done"],
    ],
  );
});

test("a task carries its brief, run and cost; unknown stays null", async () => {
  const source = core({
    tasks: [
      task(1, {
        brief: { schema_version: 1, expected_result: "It greets", acceptance_criteria: ["a", "b"], notes: "" },
        latest_run: { id: "r1", status: "running", status_reason: null, workflow_revision: 2 },
        cost_usd_micros: 1_250_000,
      }),
      task(2, { cost_usd_micros: null }),
      task(3),
    ],
  });
  const { data } = await source.load(view);
  const [first, second, third] = data.tasks;
  assert.deepEqual(
    [first.id, first.project, first.brief, first.criteria, first.runId, first.cost, first.budget],
    [task(1).id, "p1", "It greets", "a\nb", "r1", 1.25, null],
  );
  assert.deepEqual([first.log, first.steps, first.graph], [[], {}, undefined]);
  assert.equal(second.cost, null);
  assert.equal(third.cost, null);
  assert.equal(third.runId, null);
});

test("no projects gives an empty workspace, and rev grows on each load", async () => {
  const source = core({ projects: [] });
  const first = await source.load(view);
  assert.deepEqual(
    [first.data.projects, first.data.tasks, first.data.audit, first.data.members, first.data.errors],
    [[], [], [], [], {}],
  );
  assert.ok((await source.load(view)).rev > first.rev);
});

test("a project has no invented graph, profiles or incidents", async () => {
  const { data } = await core().load(view);
  assert.deepEqual(data.projects[0], {
    ...PROJECTS[0],
    description: "",
    repository: null,
    resources: [],
    targets: {},
    graph: [],
    profiles: {},
    version: 0,
    incidents: [],
  });
});

test("a failed slice reports the error on its screen", async () => {
  const fetchImpl = async (path) => {
    if (path === "/api/v1/projects") return answer(200, { projects: PROJECTS });
    return answer(500, { error: { code: "boom", message: "boom" } });
  };
  const { data } = await createCoreSource(createClient({ fetchImpl })).load(view);
  assert.ok(data.errors.board);
  assert.equal(data.projects.length, 1);
});

test("session maps the core member onto an account", async () => {
  assert.deepEqual((await core().session()).account, {
    id: "m1",
    name: "Olha Owner",
    role: "admin",
    provider: "Keycloak",
  });
  const observer = { ...MEMBER, member: { ...MEMBER.member, role: "observer" } };
  assert.equal((await core({ session: observer }).session()).account.role, "reader");
  assert.equal((await core({ session: null }).session()).state, "signedOut");
  assert.equal((await core({ session: { state: "unclaimed", csrf_token: "c" } }).session()).state, "unclaimed");
});

test("apiGet and apiPost use the session, the CSRF token and ApiError", async () => {
  const seen = [];
  const fetchImpl = async (path, init = {}) => {
    seen.push({ path, headers: init.headers, body: init.body });
    if (path === "/api/v1/auth/session") return answer(200, MEMBER);
    if (path === "/api/v1/things") return answer(200, { ok: true });
    return answer(409, { error: { code: "conflict", message: "conflict", current_revision: 3 } });
  };
  const client = createClient({ fetchImpl });
  assert.deepEqual(await apiGet(client, "/api/v1/things"), { ok: true });
  assert.deepEqual(await apiPost(client, "/api/v1/things", { a: 1 }), { ok: true });
  assert.equal(seen.at(-1).headers["X-CSRF-Token"], "csrf");
  assert.equal(seen.at(-1).body, '{"a":1}');
  await assert.rejects(apiGet(client, "/api/v1/nothing"), { status: 409, code: "conflict", currentRevision: 3 });
});
