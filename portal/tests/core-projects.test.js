import { test } from "node:test";
import assert from "node:assert/strict";
import { createClient } from "../src/api/client.ts";
import { createCoreSource } from "../src/data/core-source.js";
import { MEMBER } from "./core-mock.js";

const answer = (status, body) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const view = { page: "projects", id: null, projectId: null };

function core({ projects = [], post } = {}) {
  const seen = [];
  const fetchImpl = async (path, init = {}) => {
    const method = init.method ?? "GET";
    seen.push({ path, method, headers: init.headers, body: init.body });
    if (path === "/api/v1/auth/session") return answer(200, MEMBER);
    if (path === "/api/v1/projects" && method === "POST") return post();
    if (path === "/api/v1/projects") return answer(200, { projects });
    if (/\/tasks$/.test(path)) return answer(200, { tasks: [] });
    return answer(404, { error: { code: "not_found", message: "no" } });
  };
  return { source: createCoreSource(createClient({ fetchImpl })), seen };
}
const actionsOf = (source, reload = async () => {}) => source.actions({ account: {}, reload, fail() {} });

test("a project keeps the repository the core reports, and null without one", async () => {
  const { source } = core({
    projects: [
      { id: "p1", slug: "one", name: "One", repository: "acme/one" },
      { id: "p2", slug: "two", name: "Two", repository: null },
    ],
  });
  const { data } = await source.load(view);
  assert.deepEqual(data.projects.map((p) => p.repository), ["acme/one", null]);
});

test("the core source can create a project", () => {
  assert.equal(core().source.can("createProject"), true);
});

test("createProject posts slug and name with the CSRF token, reloads and returns the new id", async () => {
  const { source, seen } = core({
    post: () => answer(201, { project: { id: "p9", slug: "nine", name: "Nine" } }),
  });
  let reloads = 0;
  const id = await actionsOf(source, async () => void reloads++).createProject({
    slug: "nine",
    name: "Nine",
    description: "not sent",
  });
  assert.equal(id, "p9");
  assert.equal(reloads, 1);
  const post = seen.find((call) => call.method === "POST");
  assert.equal(post.path, "/api/v1/projects");
  assert.deepEqual(JSON.parse(post.body), { slug: "nine", name: "Nine" });
  assert.equal(post.headers["X-CSRF-Token"], "csrf");
});

for (const [status, code, message] of [
  [409, "project_exists", /already exists/],
  [422, "invalid_request", /refused the name or slug/],
  [500, "internal", /Could not add the project/],
]) {
  test(`createProject explains a ${status} answer and does not reload`, async () => {
    const { source } = core({ post: () => answer(status, { error: { code, message: code } }) });
    let reloads = 0;
    await assert.rejects(
      actionsOf(source, async () => void reloads++).createProject({ slug: "a", name: "A" }),
      message,
    );
    assert.equal(reloads, 0);
  });
}
