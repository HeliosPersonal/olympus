import { test } from "node:test";
import assert from "node:assert/strict";
import { createClient } from "../src/api/client.ts";
import { createCoreSource } from "../src/data/core-source.js";
import access from "../src/data/core/access.js";
import { MEMBER, PROJECTS } from "./core-mock.js";

const answer = (status, body) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

function core() {
  const fetchImpl = async (path) => {
    if (path === "/api/v1/auth/session") return answer(200, MEMBER);
    if (path === "/api/v1/projects") return answer(200, { projects: PROJECTS });
    if (path.endsWith("/tasks")) return answer(200, { tasks: [] });
    return answer(404, { error: { code: "not_found", message: "no" } });
  };
  return createCoreSource(createClient({ fetchImpl }));
}

test("the access screen has core data", () => {
  assert.equal(access.unavailable, null);
  assert.equal(core().unavailable("access"), null);
});

test("the access page loads the session times, other pages do not", async () => {
  const source = core();
  const { data } = await source.load({ page: "access", id: null, projectId: null });
  assert.deepEqual(data.session, { expiresAt: MEMBER.expires_at });
  assert.deepEqual(data.errors, {});
  const board = await source.load({ page: "board", id: null, projectId: null });
  assert.equal(board.data.session, undefined);
});
