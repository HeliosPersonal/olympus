import { test, mock } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

const portal = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = (rel) => readFileSync(path.join(portal, rel), "utf8");
const npm = (...args) =>
  spawnSync("npm", args, { cwd: portal, encoding: "utf8", timeout: 240000 });

const jsonResponse = (status, body) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
const apiError = (status, code, extra = {}) =>
  jsonResponse(status, { error: { code, message: code, ...extra } });

const SESSION = {
  state: "member",
  member: { id: "m1", display_name: "Owner", role: "owner" },
  csrf_token: "csrf-from-session",
  auth_time: "2026-01-01T00:00:00Z",
  expires_at: "2026-01-01T12:00:00Z",
};

async function modules() {
  const client = await import("../src/api/client.ts");
  const outcome = await import("../src/api/outcome.ts");
  return { client, outcome };
}

test("build_succeeds_and_keeps_stack", () => {
  const pkg = JSON.parse(read("package.json"));
  const deps = { ...pkg.dependencies, ...pkg.devDependencies };
  for (const name of ["react", "vite", "@heroui/react"]) {
    assert.ok(deps[name], `package.json must still list ${name}`);
  }
  const screen = read("src/ui/poc-run.tsx");
  assert.match(
    screen,
    /import\s*\{[^}]*\bButton\b[^}]*\}\s*from\s*["']@heroui\/react["']/,
    "the PoC screen must use Button from @heroui/react",
  );
  const build = npm("run", "build");
  assert.equal(build.status, 0, `npm run build failed:\n${build.stdout}\n${build.stderr}`);
});

test("css_uses_only_existing_dark_tokens", () => {
  const css = read("src/styles/poc-run.css");
  assert.doesNotMatch(css, /#[0-9a-fA-F]{3,8}\b/, "no hex colour literal");
  assert.doesNotMatch(css, /\brgba?\(/, "no rgb( literal");
  assert.doesNotMatch(css, /\bhsla?\(/, "no hsl( literal");
  assert.doesNotMatch(css, /prefers-color-scheme\s*:\s*light/);
  assert.match(css, /prefers-reduced-motion\s*:\s*reduce/);
  assert.match(css, /data-motion=["']?reduced["']?/);
});

test("client_exposes_only_slice_methods", async () => {
  const { client } = await modules();
  const api = client.createClient({ fetchImpl: async () => jsonResponse(200, {}) });
  assert.deepEqual(Object.keys(api).sort(), [
    "artifactUrl",
    "cancelRun",
    "createTask",
    "editTask",
    "getRun",
    "getRunGraph",
    "getTask",
    "listArtifacts",
    "listAttempts",
    "listProjects",
    "listTasks",
    "queueTask",
    "rerunFromStep",
    "session",
    "startRun",
    "startTask",
  ]);
  const check = npm("run", "typecheck");
  assert.equal(check.status, 0, `npm run typecheck failed:\n${check.stdout}\n${check.stderr}`);
});

test("classify_maps_statuses", async () => {
  const { client, outcome } = await modules();
  const cases = [
    [() => apiError(401, "unauthenticated"), "unauthenticated"],
    [() => apiError(403, "forbidden"), "denied"],
    [() => apiError(404, "artifact_not_found"), "denied"],
    [() => apiError(409, "stale_task_revision", { current_revision: 2 }), "stale"],
    [() => Promise.reject(new TypeError("fetch failed")), "unreachable"],
    [() => apiError(500, "internal"), "error"],
  ];
  const seen = [];
  for (const [respond] of cases) {
    const api = client.createClient({ fetchImpl: async () => respond() });
    let caught;
    try {
      await api.listProjects();
    } catch (err) {
      caught = err;
    }
    assert.ok(caught, "a non-2xx response or network failure must throw");
    seen.push(outcome.classify(caught));
  }
  assert.deepEqual(seen, [
    "unauthenticated",
    "denied",
    "denied",
    "stale",
    "unreachable",
    "error",
  ]);
  const api = client.createClient({
    fetchImpl: async () => apiError(409, "stale_task_revision", { current_revision: 2 }),
  });
  await assert.rejects(api.listProjects(), (err) => {
    assert.ok(err instanceof client.ApiError);
    assert.equal(err.status, 409);
    assert.equal(err.code, "stale_task_revision");
    assert.equal(err.currentRevision, 2);
    return true;
  });
});

test("start_sends_idempotency_and_csrf", async () => {
  const { client } = await modules();
  const calls = [];
  const fetchImpl = async (url, init = {}) => {
    calls.push({ url: String(url), init });
    if (String(url).endsWith("/api/v1/auth/session")) return jsonResponse(200, SESSION);
    return jsonResponse(201, { run: { id: "r1" }, steps: [], replayed: false });
  };
  const api = client.createClient({ fetchImpl });
  await api.session();
  const body = { task_id: "t1", expected_task_revision: 1 };
  await api.startRun("p1", body, "key-123");
  const post = calls.find((c) => c.url.endsWith("/api/v1/projects/p1/runs"));
  assert.ok(post, "startRun must POST /api/v1/projects/p1/runs");
  assert.equal(post.init.method, "POST");
  const headers = new Headers(post.init.headers);
  assert.equal(headers.get("Idempotency-Key"), "key-123");
  assert.equal(headers.get("X-CSRF-Token"), "csrf-from-session");
  assert.equal(headers.get("Content-Type"), "application/json");
  assert.equal(post.init.credentials, "same-origin");
  assert.deepEqual(JSON.parse(post.init.body), body);
});

test("source_revision_reads_authenticated_project_endpoint", async () => {
  const { client } = await modules();
  const calls = [];
  const sha = "0123456789abcdef0123456789abcdef01234567";
  const api = client.createClient({ fetchImpl: async (url, init = {}) => {
    calls.push({ url: String(url), init });
    return jsonResponse(200, { source_revision: sha });
  } });
  assert.equal(await client.sourceRevision(api, "p1"), sha);
  assert.equal(calls.length, 1);
  assert.ok(calls[0].url.endsWith("/api/v1/projects/p1/source-revision"));
  assert.equal(calls[0].init.credentials, "same-origin");
  assert.ok(!calls[0].init.method || calls[0].init.method === "GET");
});

test("request_times_out_after_5s", async (t) => {
  const { client, outcome } = await modules();
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const fetchImpl = (_url, init = {}) =>
    new Promise((_resolve, reject) => {
      init.signal?.addEventListener("abort", () =>
        reject(new DOMException("aborted", "AbortError")),
      );
    });
  const api = client.createClient({ fetchImpl });
  const pending = api.listProjects();
  const settled = pending.then(
    () => ({ ok: true }),
    (err) => ({ err }),
  );
  for (let i = 0; i < 10; i++) await Promise.resolve();
  t.mock.timers.tick(4999);
  for (let i = 0; i < 10; i++) await Promise.resolve();
  t.mock.timers.tick(1);
  const result = await settled;
  assert.ok(result.err, "request must fail after 5000 ms");
  assert.ok(result.err instanceof client.ApiUnreachable);
  assert.equal(outcome.classify(result.err), "unreachable");
});

test("backoff_and_stale_rules", async () => {
  const poll = await import("../src/api/poll.ts");
  assert.equal(poll.POLL_INTERVAL_MS, 2000);
  assert.equal(poll.STALE_AFTER_MS, 10000);
  assert.deepEqual([1, 2, 3, 4, 5].map(poll.backoffMs), [4000, 8000, 15000, 15000, 15000]);
  assert.equal(poll.isStale(0, 10001), true);
  assert.equal(poll.isStale(0, 10000), false);
  assert.equal(poll.isStale(null, 99999), false);
  for (const status of ["running", "blocked", "cancelling"]) {
    assert.equal(poll.shouldPoll(status), true, status);
  }
  for (const status of ["succeeded", "failed", "cancelled"]) {
    assert.equal(poll.shouldPoll(status), false, status);
  }
});

test("getDelivery reads the delivery route", async () => {
  const { client } = await modules();
  assert.equal(typeof client.getDelivery, "function", "client.ts must export getDelivery");
  const delivery = {
    run_id: "r1",
    branches: [
      { role: "developer", branch: "olympus/t-1-0192a3b4-developer", base_sha: "a".repeat(40), head_sha: "b".repeat(40) },
      { role: "qa", branch: "olympus/t-1-0192a3b4-qa", base_sha: "a".repeat(40), head_sha: null },
    ],
    verdicts: [
      {
        id: "v1",
        outcome: "pass",
        brief_revision: 1,
        developer_sha: "b".repeat(40),
        qa_sha: "c".repeat(40),
        composed_tree_sha: "d".repeat(40),
        status: "invalidated",
        reasons: ["developer_sha_changed"],
        evidence_artifact_id: "e1",
      },
    ],
  };
  const calls = [];
  const api = client.createClient({
    fetchImpl: async (url, init = {}) => {
      calls.push({ url: String(url), init });
      return jsonResponse(200, delivery);
    },
  });
  assert.deepEqual(await client.getDelivery(api, "p 1", "r/1"), delivery);
  assert.equal(calls.length, 1, "one read, without a session request");
  assert.equal(calls[0].url, "/api/v1/projects/p%201/runs/r%2F1/delivery");
  assert.equal(calls[0].init.method ?? "GET", "GET");
  assert.equal(calls[0].init.credentials, "same-origin");
});
