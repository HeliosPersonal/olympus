// Starts the Rust API fixture beside Vite (T10): seed database, fake OIDC, olympus-api and a
// JSON control server on 127.0.0.1:4181. Needs OLYMPUS_TEST_DATABASE_URL (disposable PostgreSQL).
import { spawn, spawnSync } from "node:child_process";
import { createHmac, randomBytes } from "node:crypto";
import { createServer } from "node:http";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { startFakeOidc } from "./fake-oidc.mjs";

if (!process.env.OLYMPUS_TEST_DATABASE_URL?.trim()) {
  console.error(
    "OLYMPUS_TEST_DATABASE_URL is not set. Integration tests need a disposable PostgreSQL: run 'docker compose up -d postgres' and export OLYMPUS_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55432/postgres.",
  );
  process.exit(1);
}

if (!process.env.OLYMPUS_TEST_FIXTURE_TOKEN?.trim()) {
  console.error(
    "OLYMPUS_TEST_FIXTURE_TOKEN is not set. The Rust API fixture only runs against a disposable database: run it through tools/sdd/postgres-fixture.sh.",
  );
  process.exit(1);
}

const root = resolve(import.meta.dirname, "../../..");
const targetDir = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, "target");
const apiBinary = join(targetDir, "debug", "olympus-api");
const fixtureBinary = join(targetDir, "debug", "examples", "poc_fixture");
const releaseBinary = join(targetDir, "debug", "examples", "release_fixture");
const adminBinary = join(targetDir, "debug", "olympus-admin");
const intakeBinary = join(targetDir, "debug", "examples", "task_intake_fixture");
const workDir = join(tmpdir(), "olympus-poc-fixture");
const artifactRoot = join(workDir, "artifacts");
const repoCache = join(workDir, "cache");
const worktreeRoot = join(workDir, "worktrees");
const API = "http://127.0.0.1:4180";
const DATABASE = "olympus_poc_fixture";

const build = spawnSync("cargo", ["build", "-q", "-p", "olympus-api", "--features", "fixture", "--bin", "olympus-api", "--bin", "olympus-admin", "--example", "poc_fixture", "--example", "release_fixture"], {
  cwd: root,
  stdio: "inherit",
});
if (build.status !== 0) process.exit(build.status ?? 1);
const intakeBuild = spawnSync("cargo", ["build", "-q", "-p", "olympus-orchestrator", "--example", "task_intake_fixture"], {
  cwd: root,
  stdio: "inherit",
});
if (intakeBuild.status !== 0) process.exit(intakeBuild.status ?? 1);

const secrets = {
  OLYMPUS_OIDC_CLIENT_SECRET: randomBytes(24).toString("hex"),
  OLYMPUS_AGENT_TOKEN_KEY: randomBytes(32).toString("base64"),
  OLYMPUS_GITHUB_WEBHOOK_SECRET: randomBytes(24).toString("hex"),
  OLYMPUS_OWNER_CHANNEL_KEY: randomBytes(32).toString("base64"),
};

function fixture(args) {
  const result = spawnSync(fixtureBinary, args, { cwd: root, encoding: "utf8", env: process.env });
  if (result.status !== 0) throw new Error(`poc_fixture ${args[0]} failed: ${result.stderr || result.stdout}`);
  return result.stdout.trim();
}

function releaseFixture(args) {
  const result = spawnSync(releaseBinary, args, { cwd: root, encoding: "utf8", env: process.env, timeout: 30000 });
  if (result.status !== 0) throw new Error(`release_fixture ${args[0]} failed: ${result.stderr || result.stdout}`);
  return JSON.parse(result.stdout.trim());
}

function command(binary, args, env) {
  const result = spawnSync(binary, args, { cwd: root, encoding: "utf8", env: { ...process.env, ...env }, timeout: 30000 });
  if (result.status !== 0) throw new Error(`${binary} ${args.join(" ")} failed: ${result.stderr || result.stdout}`);
  return result.stdout.trim();
}

// No orchestrator runs here, so the launcher writes what its refresh would: a bare mirror with
// a default branch, bound to the repository of the project. "Start run" reads its head.
function seedMirror(slug) {
  const repository = `fixture-owner/${slug}`;
  command(adminBinary, ["set-repository", "--slug", slug, "--repo", repository], { OLYMPUS_DATABASE_URL: seed.database_url_app });
  const dir = join(repoCache, `${slug}.git`);
  const identity = { GIT_AUTHOR_NAME: "fixture", GIT_AUTHOR_EMAIL: "fixture@example.invalid", GIT_COMMITTER_NAME: "fixture", GIT_COMMITTER_EMAIL: "fixture@example.invalid" };
  command("git", ["init", "--quiet", "--bare", dir]);
  const tree = command("git", ["-C", dir, "hash-object", "-w", "-t", "tree", "/dev/null"]);
  const commit = command("git", ["-C", dir, "commit-tree", tree, "-m", "fixture"], identity);
  command("git", ["-C", dir, "update-ref", "refs/remotes/origin/main", commit]);
  command("git", ["-C", dir, "symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
  writeFileSync(join(dir, "olympus-fetch-repository"), repository);
  return commit;
}

let seed = null;
function seedDatabase() {
  rmSync(workDir, { recursive: true, force: true });
  mkdirSync(artifactRoot, { recursive: true });
  seed = JSON.parse(fixture(["seed", "--database", DATABASE, "--artifact-root", artifactRoot]));
  mkdirSync(repoCache, { recursive: true });
  mkdirSync(worktreeRoot, { recursive: true });
  const heads = ["constant-learning", "other-project", "empty"].map((slug) => seedMirror(slug));
  // The specs compare what "Start run" sends with the head of the main project's mirror.
  seed.source_revision = heads[0];
}

let api = null;
// "fake" after `POST /reset {"cost":"fake"}`: the next API reports fixed cost figures.
let costMode;
function apiEnv() {
  return {
    ...process.env,
    ...secrets,
    OLYMPUS_ENV: "development",
    OLYMPUS_FIXTURE_COST: costMode,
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
    OLYMPUS_TELEGRAM_BOT_USERNAME: "olympus_test_bot",
  };
}

const healthy = async () => {
  try {
    return (await fetch(`${API}/healthz`, { signal: AbortSignal.timeout(1000) })).status === 200;
  } catch {
    return false;
  }
};
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function startApi() {
  if (api) return;
  const child = spawn(apiBinary, [], { cwd: root, env: apiEnv(), stdio: "ignore" });
  api = child;
  child.once("exit", () => {
    if (api === child) api = null;
  });
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    if (!api) throw new Error("olympus-api exited during start");
    if (await healthy()) return;
    await sleep(100);
  }
  throw new Error("olympus-api did not become healthy within 15 s");
}

async function stopApi() {
  const child = api;
  if (!child) return;
  const exited = new Promise((done) => child.once("exit", done));
  child.kill("SIGTERM");
  const timer = setTimeout(() => child.kill("SIGKILL"), 10000);
  await exited;
  clearTimeout(timer);
  api = null;
}

// The free-text analysis worker with its deterministic analyst.
let intake = null;
async function startIntake() {
  if (intake) return;
  const child = spawn(intakeBinary, [], {
    cwd: root,
    env: { ...process.env, OLYMPUS_DATABASE_URL: seed.database_url_app },
    stdio: ["ignore", "pipe", "inherit"],
  });
  intake = child;
  child.once("exit", () => {
    if (intake === child) intake = null;
  });
  await new Promise((done, fail) => {
    const timer = setTimeout(() => fail(new Error("task_intake_fixture was not ready within 15 s")), 15000);
    let out = "";
    child.stdout.on("data", (chunk) => {
      out += chunk;
      if (/^ready$/m.test(out)) {
        clearTimeout(timer);
        done();
      }
    });
    child.once("exit", () => {
      clearTimeout(timer);
      fail(new Error("task_intake_fixture exited during start"));
    });
  });
}

async function stopIntake() {
  const child = intake;
  if (!child) return;
  const exited = new Promise((done) => child.once("exit", done));
  child.kill("SIGTERM");
  const timer = setTimeout(() => child.kill("SIGKILL"), 10000);
  await exited;
  clearTimeout(timer);
  intake = null;
}

const oidc = await startFakeOidc({ port: 4182, audience: "olympus-portal" });
seedDatabase();
await startIntake();
await startApi();

// Stands in for the gateway: signs a 60-second `oc1` token and forwards one update to the API.
async function botUpdate(update) {
  const signed = `oc1.${Math.floor(Date.now() / 1000) + 60}`;
  const key = Buffer.from(secrets.OLYMPUS_OWNER_CHANNEL_KEY, "base64");
  const signature = createHmac("sha256", key).update(signed).digest("base64url");
  return fetch(`${API}/api/v1/owner-channel/updates`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${signed}.${signature}` },
    body: JSON.stringify(update),
    signal: AbortSignal.timeout(10000),
  });
}

const body = (req) =>
  new Promise((done) => {
    let raw = "";
    req.on("data", (chunk) => (raw += chunk));
    req.on("end", () => done(raw ? JSON.parse(raw) : {}));
  });

const control = createServer(async (req, res) => {
  const send = (status, value) => {
    res.writeHead(status, { "content-type": "application/json" });
    res.end(JSON.stringify(value));
  };
  try {
    const origin = req.headers.origin;
    if (origin !== undefined && origin !== "http://127.0.0.1:4173") return send(403, { error: "forbidden_origin" });
    if (req.method === "POST" && !/^application\/json\s*(;|$)/i.test(req.headers["content-type"] ?? "")) {
      return send(415, { error: "json_required" });
    }
    const path = new URL(req.url, "http://127.0.0.1").pathname;
    const input = req.method === "POST" ? await body(req) : {};
    if (req.method === "GET" && path === "/ready") return (await healthy()) ? send(200, { ready: true }) : send(503, { ready: false });
    if (req.method === "GET" && path === "/seed") return send(200, seed);
    if (req.method !== "POST") return send(404, { error: "not_found" });
    if (path === "/bot-update") {
      const response = await botUpdate(input);
      res.writeHead(response.status, { "content-type": response.headers.get("content-type") ?? "application/json" });
      return res.end(await response.text());
    }
    if (path === "/identity") {
      if (!["owner-sub", "observer-sub"].includes(input.subject)) return send(400, { error: "unknown subject" });
      oidc.setSubject(input.subject);
      return send(200, { subject: input.subject });
    }
    if (path === "/stop-api") {
      await stopApi();
      return send(200, { stopped: true });
    }
    if (path === "/start-api") {
      await startApi();
      return send(200, { started: true });
    }
    if (path === "/restart-api") {
      await stopApi();
      await startApi();
      return send(200, { restarted: true });
    }
    if (path === "/reset") {
      await stopApi();
      await stopIntake();
      costMode = input.cost === "fake" ? "fake" : undefined;
      seedDatabase();
      await startIntake();
      await startApi();
      return send(200, seed);
    }
    if (path === "/advance") {
      const out = fixture(["advance", "--run", input.run_id, "--node", input.node_key, "--result", input.result]);
      return send(200, JSON.parse(out));
    }
    if (path === "/seed-release") return send(200, releaseFixture(["seed", "--run", input.run_id]));
    if (path === "/confirm-release") return send(200, releaseFixture(["confirm", "--run", input.run_id]));
    if (path === "/rollback-release") return send(200, releaseFixture(["rollback", "--run", input.run_id]));
    if (path === "/age-session") return send(200, releaseFixture(["age-session", "--seconds", String(input.seconds)]));
    if (path === "/edit-task") {
      return send(200, JSON.parse(fixture(["edit-task", "--task", input.task_id])));
    }
    return send(404, { error: "not_found" });
  } catch (error) {
    return send(500, { error: String(error?.message ?? error) });
  }
});
await new Promise((done) => control.listen(4181, "127.0.0.1", done));

let closing = false;
async function shutdown() {
  if (closing) return;
  closing = true;
  control.close();
  await stopApi().catch(() => {});
  await stopIntake().catch(() => {});
  await oidc.close();
  process.exit(0);
}
process.on("SIGTERM", shutdown);
process.on("SIGINT", shutdown);
