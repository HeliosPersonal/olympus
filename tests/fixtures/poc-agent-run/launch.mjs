// Starts the agent delivery fixture beside Vite (agent-delivery T10): seed database, the fake
// world (GitHub and CI), fake OIDC, olympus-api, the orchestrator and a JSON control server on
// 127.0.0.1:4181. Needs a disposable PostgreSQL: run it through tools/sdd/postgres-fixture.sh.
import { spawn, spawnSync } from "node:child_process";
import { createHmac, randomBytes } from "node:crypto";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { startFakeOidc } from "../rust-api/fake-oidc.mjs";
import { demoPage } from "./demo-page.mjs";

for (const name of ["OLYMPUS_TEST_DATABASE_URL", "OLYMPUS_TEST_FIXTURE_TOKEN"]) {
  if (!process.env[name]?.trim()) {
    console.error(`${name} is not set. Run the agent fixture through tools/sdd/postgres-fixture.sh.`);
    process.exit(1);
  }
}

const root = resolve(import.meta.dirname, "../../..");
const targetDir = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, "target");
const apiBinary = join(targetDir, "debug", "olympus-api");
const seedBinary = join(targetDir, "debug", "examples", "poc_fixture");
const sliceBinary = join(targetDir, "debug", "examples", "agent_slice_fixture");
const adminBinary = join(targetDir, "debug", "olympus-admin");
const intakeBinary = join(targetDir, "debug", "examples", "task_intake_fixture");
const baseDir = join(tmpdir(), "olympus-agent-fixture");
const workDir = join(baseDir, "work");
const artifactRoot = join(baseDir, "artifacts");
// The same directories as the `world` process uses under its work directory.
const repoCache = join(workDir, "cache");
const worktreeRoot = join(workDir, "worktrees");
const PROJECT = "constant-learning";
const REPOSITORY = "fixture-owner/constant-learning";
const API = "http://127.0.0.1:4180";
const DATABASE = "olympus_poc_fixture";
// OLYMPUS_DEMO=1 (tools/demo.sh) adds the control page, the manual release actions and the
// free-text analyst.
const DEMO = process.env.OLYMPUS_DEMO === "1";
const releaseBinary = join(targetDir, "debug", "examples", "release_fixture");
const CONTROL = "http://127.0.0.1:4181";
// A stop or a start of a process fails after this.
const PROCESS_DEADLINE = 30000;
const sliceFlags = ["--database", DATABASE, "--work-dir", workDir, "--artifact-root", artifactRoot];
// Warnings and errors of every process reach this output.
const env = { ...process.env, RUST_LOG: process.env.RUST_LOG ?? "warn" };

for (const args of [
  ["-p", "olympus-api", "--features", "fixture", "--bin", "olympus-api", "--bin", "olympus-admin", "--example", "poc_fixture"],
  ["-p", "olympus-orchestrator", "--example", "agent_slice_fixture"],
  ...(DEMO
    ? [
        ["-p", "olympus-api", "--features", "fixture", "--example", "release_fixture"],
        ["-p", "olympus-orchestrator", "--example", "task_intake_fixture"],
      ]
    : []),
]) {
  const build = spawnSync("cargo", ["build", "-q", ...args], { cwd: root, stdio: "inherit" });
  if (build.status !== 0) process.exit(build.status ?? 1);
}

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const children = new Set();
// Whatever ends the launcher, no child outlives it.
process.on("exit", () => {
  for (const child of children) child.kill("SIGKILL");
});

const ended = (child) => child.exitCode !== null || child.signalCode !== null;

function start(name, binary, args, childEnv, stdout) {
  const child = spawn(binary, args, { cwd: root, env: childEnv, stdio: ["ignore", stdout, "inherit"] });
  const proc = { name, child, stopping: false };
  children.add(child);
  child.once("error", (error) => {
    children.delete(child);
    console.error(`${name} did not start: ${error.message}`);
  });
  child.once("exit", (code, signal) => {
    children.delete(child);
    if (!proc.stopping && !closing) console.error(`${name} exited alone: ${signal ?? code}`);
  });
  return proc;
}

async function stop(proc) {
  if (!proc || ended(proc.child)) return;
  proc.stopping = true;
  const exited = new Promise((done) => proc.child.once("exit", done));
  proc.child.kill("SIGTERM");
  let late = false;
  const timer = setTimeout(() => {
    late = true;
    proc.child.kill("SIGKILL");
  }, PROCESS_DEADLINE);
  await exited;
  clearTimeout(timer);
  if (late) throw new Error(`${proc.name} did not stop within ${PROCESS_DEADLINE} ms`);
}

// Waits for the line that `ready` accepts; a process that is not ready in time is stopped.
async function startReady(name, binary, args, childEnv, ready) {
  const proc = start(name, binary, args, childEnv, "pipe");
  let timer;
  try {
    proc.line = await new Promise((done, failed) => {
      createInterface({ input: proc.child.stdout }).on("line", (line) => {
        const value = ready(line);
        if (value) return done(value);
        console.log(`${name}: ${line}`);
      });
      proc.child.once("exit", () => failed(new Error(`${name} exited during start`)));
      proc.child.once("error", failed);
      timer = setTimeout(() => failed(new Error(`${name} was not ready in time`)), PROCESS_DEADLINE);
    });
  } catch (error) {
    await stop(proc);
    throw error;
  } finally {
    clearTimeout(timer);
  }
  return proc;
}

// A process of agent_slice_fixture prints one JSON `ready` line.
const startSlice = (name) =>
  startReady(name, sliceBinary, [name, ...sliceFlags], env, (line) => {
    try {
      const value = JSON.parse(line);
      return value.event === "ready" && value;
    } catch {
      return false;
    }
  });

// The free-text analysis worker with its deterministic analyst; it prints a plain `ready`.
const startIntake = () =>
  startReady(
    "task_intake_fixture",
    intakeBinary,
    [],
    { ...env, OLYMPUS_DATABASE_URL: seed.database_url_app },
    (line) => line === "ready",
  );

// Runs a command of a fixture binary to its end without blocking the fake OIDC.
function run(binary, args, extraEnv = {}) {
  return new Promise((done, failed) => {
    const child = spawn(binary, args, {
      cwd: root,
      env: { ...env, ...extraEnv },
      stdio: ["ignore", "pipe", "pipe"],
      timeout: PROCESS_DEADLINE,
    });
    let out = "";
    let errors = "";
    child.stdout.on("data", (chunk) => (out += chunk));
    child.stderr.on("data", (chunk) => (errors += chunk));
    child.once("error", failed);
    child.once("close", (code) =>
      code === 0 ? done(JSON.parse(out)) : failed(new Error(`${args[0]} failed: ${errors || out}`)),
    );
  });
}

const secrets = {
  OLYMPUS_OIDC_CLIENT_SECRET: randomBytes(24).toString("hex"),
  OLYMPUS_AGENT_TOKEN_KEY: randomBytes(32).toString("base64"),
  OLYMPUS_GITHUB_WEBHOOK_SECRET: randomBytes(24).toString("hex"),
  ...(DEMO ? { OLYMPUS_OWNER_CHANNEL_KEY: randomBytes(32).toString("base64") } : {}),
};

let seed = null;
let oidc = null;
let world = null;
let api = null;
let orchestrator = null;
let intake = null;
let closing = false;

const healthy = async () => {
  try {
    return (await fetch(`${API}/healthz`, { signal: AbortSignal.timeout(1000) })).status === 200;
  } catch {
    return false;
  }
};

// The API resolves a source revision only from a mirror that is bound to the repository of the
// project. No refresh runs here, so the launcher binds it; the `world` process then fetches.
async function bindMirror() {
  await run(adminBinary, ["set-repository", "--slug", PROJECT, "--repo", REPOSITORY], {
    OLYMPUS_DATABASE_URL: seed.database_url_app,
  });
  const dir = join(repoCache, `${PROJECT}.git`);
  mkdirSync(repoCache, { recursive: true });
  const init = spawnSync("git", ["init", "--quiet", "--bare", dir], { stdio: "inherit", timeout: PROCESS_DEADLINE });
  if (init.status !== 0) throw new Error("git init of the mirror failed");
  writeFileSync(join(dir, "olympus-fetch-repository"), REPOSITORY);
}

async function startApi() {
  if (api && !ended(api.child)) return;
  api = start(
    "olympus-api",
    apiBinary,
    [],
    {
      ...env,
      ...secrets,
      OLYMPUS_ENV: "development",
      OLYMPUS_DATABASE_URL: seed.database_url_app,
      OLYMPUS_API_BIND: "127.0.0.1:4180",
      OLYMPUS_PUBLIC_ORIGIN: "http://127.0.0.1:4173",
      OLYMPUS_ALLOWED_HOSTS: "127.0.0.1:4173,127.0.0.1:4180",
      OLYMPUS_OIDC_ISSUER: "http://127.0.0.1:4182",
      OLYMPUS_OIDC_CLIENT_ID: "olympus-portal",
      OLYMPUS_OIDC_AUTHORIZE_URL: "http://127.0.0.1:4182/authorize",
      OLYMPUS_OIDC_TOKEN_URL: "http://127.0.0.1:4182/token",
      OLYMPUS_OIDC_JWKS_URL: "http://127.0.0.1:4182/jwks",
      OLYMPUS_ARTIFACT_ROOT: artifactRoot,
      OLYMPUS_REPO_CACHE: repoCache,
      OLYMPUS_WORKTREE_ROOT: worktreeRoot,
      OLYMPUS_GITHUB_PINS: "[]",
      ...(DEMO ? { OLYMPUS_TELEGRAM_BOT_USERNAME: "olympus_test_bot" } : {}),
    },
    "ignore",
  );
  const deadline = Date.now() + PROCESS_DEADLINE;
  while (Date.now() < deadline) {
    if (ended(api.child)) throw new Error("olympus-api exited during start");
    if (await healthy()) return;
    await sleep(100);
  }
  throw new Error("olympus-api did not become healthy in time");
}

async function startOrchestrator() {
  if (orchestrator && !ended(orchestrator.child)) return;
  orchestrator = await startSlice("orchestrator");
}

async function shutdown(code = 0) {
  if (closing) return;
  closing = true;
  control.close();
  for (const proc of [orchestrator, intake, api, world]) {
    await stop(proc).catch((error) => {
      console.error(error.message);
      code = 1;
    });
  }
  await oidc?.close();
  rmSync(baseDir, { recursive: true, force: true });
  process.exit(code);
}

// Stands in for the Telegram gateway: signs a 60-second `oc1` token and forwards one update.
async function botUpdate(update) {
  const signed = `oc1.${Math.floor(Date.now() / 1000) + 60}`;
  const key = Buffer.from(secrets.OLYMPUS_OWNER_CHANNEL_KEY, "base64");
  const signature = createHmac("sha256", key).update(signed).digest("base64url");
  const response = await fetch(`${API}/api/v1/owner-channel/updates`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${signed}.${signature}` },
    body: JSON.stringify(update),
    signal: AbortSignal.timeout(10000),
  });
  return { status: response.status, reply: await response.text() };
}

let updateId = 0;
let subject = "owner-sub";

// The routes of the control page; `undefined` when the path is not one of them.
async function demoPost(path, input) {
  if (path === "/telegram") {
    const user = 4242;
    return botUpdate({
      update_id: ++updateId,
      kind: "message",
      from_user_id: user,
      chat_id: user,
      chat_type: "private",
      text: String(input.text ?? ""),
      display_name: "Demo Owner",
      callback_data: null,
      callback_query_id: null,
      message_id: updateId,
      reply_to_message_id: null,
      date: Math.floor(Date.now() / 1000),
    });
  }
  const command = { "/qualify-release": "qualify", "/confirm-release": "confirm", "/rollback-release": "rollback" }[path];
  if (!command) return undefined;
  // Accepts a run ID or a pasted portal address; the run is the last UUID in it.
  const id = String(input.run ?? "").match(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi)?.at(-1);
  if (!id) throw new Error("paste a run ID or the address of its approval page");
  return run(releaseBinary, [command, "--run", id]);
}

const body = (req) =>
  new Promise((done, failed) => {
    let raw = "";
    req.on("data", (chunk) => (raw += chunk));
    req.on("end", () => {
      try {
        done(raw ? JSON.parse(raw) : {});
      } catch (error) {
        failed(error);
      }
    });
  });

// A restart proves that a running process gave way to another one, so one that had already
// ended is an error.
async function restart(current, startAgain) {
  const before = current();
  if (!before || ended(before.child)) throw new Error(`${before?.name ?? "the process"} had already ended`);
  await stop(before);
  await startAgain();
  return { old_pid: before.child.pid, new_pid: current().child.pid };
}

const actions = {
  "/stop-orchestrator": () => stop(orchestrator),
  "/start-orchestrator": () => startOrchestrator(),
  "/restart-orchestrator": () => restart(() => orchestrator, startOrchestrator),
  "/restart-api": () => restart(() => api, startApi),
};

const control = createServer(async (req, res) => {
  const send = (status, value) => {
    res.writeHead(status, { "content-type": "application/json" });
    res.end(JSON.stringify(value));
  };
  try {
    const origin = req.headers.origin;
    const own = DEMO && origin === CONTROL;
    if (origin !== undefined && origin !== "http://127.0.0.1:4173" && !own) return send(403, { error: "forbidden_origin" });
    // A page of another host that resolves to loopback must not reach the control actions.
    if (DEMO && req.headers.host !== "127.0.0.1:4181") return send(403, { error: "forbidden_host" });
    if (req.method === "POST" && !/^application\/json\s*(;|$)/i.test(req.headers["content-type"] ?? "")) {
      return send(415, { error: "json_required" });
    }
    const { pathname: path, searchParams } = new URL(req.url, "http://127.0.0.1");
    if (req.method === "GET" && path === "/ready") return (await healthy()) ? send(200, { ready: true }) : send(503, { ready: false });
    if (req.method === "GET" && path === "/seed") return send(200, seed);
    if (DEMO && req.method === "GET" && path === "/") {
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      return res.end(demoPage);
    }
    if (DEMO && req.method === "GET" && path === "/state") {
      return send(200, { subject, orchestrator: orchestrator && !ended(orchestrator.child) ? "running" : "stopped" });
    }
    if (req.method === "GET" && path === "/report") {
      const id = searchParams.get("run") ?? "";
      if (!/^[0-9a-f-]{36}$/i.test(id)) return send(400, { error: "run must be a UUID" });
      return send(200, await run(sliceBinary, ["report", ...sliceFlags, "--run", id]));
    }
    if (req.method !== "POST") return send(404, { error: "not_found" });
    const input = await body(req);
    if (path === "/identity") {
      if (!["owner-sub", "observer-sub"].includes(input.subject)) return send(400, { error: "unknown subject" });
      oidc.setSubject(input.subject);
      subject = input.subject;
      return send(200, { subject: input.subject });
    }
    const demo = DEMO ? await demoPost(path, input) : undefined;
    if (demo !== undefined) return send(200, demo);
    if (!Object.hasOwn(actions, path)) return send(404, { error: "not_found" });
    return send(200, (await actions[path]()) ?? { done: path.slice(1) });
  } catch (error) {
    console.error(error);
    return send(500, { error: String(error?.message ?? error) });
  }
});

process.on("SIGTERM", () => void shutdown());
process.on("SIGINT", () => void shutdown());

try {
  rmSync(baseDir, { recursive: true, force: true });
  mkdirSync(workDir, { recursive: true });
  mkdirSync(artifactRoot, { recursive: true });
  seed = await run(seedBinary, ["seed", "--database", DATABASE, "--artifact-root", artifactRoot]);
  await bindMirror();
  world = await startSlice("world");
  seed.source_revision = world.line.source_revision;
  if (DEMO) await run(releaseBinary, ["prepare"]);
  oidc = await startFakeOidc({ port: 4182, audience: "olympus-portal" });
  await startApi();
  await startOrchestrator();
  if (DEMO) intake = await startIntake();
  await new Promise((done, failed) => {
    control.once("error", failed);
    control.listen(4181, "127.0.0.1", done);
  });
} catch (error) {
  console.error(error);
  await shutdown(1);
}
