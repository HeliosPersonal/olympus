import { test, expect } from "@playwright/test";
import { mockCore, task } from "./core-mock.js";
import slice from "../src/data/core/environments.js";
import { createClient } from "../src/api/client.ts";

// The Environments screen on core release records (project `prototype`).
const run = (n) => `10000000-0000-0000-0000-${String(n).padStart(12, "0")}`;
const candidate = (n, target, over = {}) => ({
  id: `c${n}`,
  run_id: run(n),
  target,
  source_sha: String(n).repeat(40),
  image_digest: "sha256:" + String(n).repeat(64),
  target_revision: null,
  state: "complete",
  verification_revision: "v1",
  verdict: { qualified: true, reasons: [] },
  implementation_commit_sha: null,
  qa_commit_sha: null,
  smoke: null,
  tests: { passed: 12, failed: 0, skipped: 1, status: "passed" },
  evidence: [],
  created_at: `2026-03-0${n}T10:00:00Z`,
  ...over,
});
// Newest first, as the route answers.
const CANDIDATES = [
  candidate(3, "production", { state: "collecting", verdict: { qualified: false, reasons: ["missing_smoke"] } }),
  candidate(2, "staging"),
  candidate(1, "staging", { state: "superseded", verdict: { qualified: false, reasons: ["superseded"] } }),
];
const TASKS = [task(2, { title: "Export results", state: "done", latest_run: { id: run(2) } })];
const OBSERVATION = {
  id: "o1",
  status: "finding",
  status_reason: "error_ratio",
  generation: 4,
  image_digest: CANDIDATES[1].image_digest,
  rollout_completed_at: "2026-03-02T11:00:00Z",
  window_start: "2026-03-02T11:00:00Z",
  ends_at: "2026-03-02T12:00:00Z",
  started_at: "2026-03-02T11:00:00Z",
  closed_at: "2026-03-02T12:00:00Z",
  samples: { generation: 6, restarts: 7, error_ratio: 8 },
  newest_sample_at: "2026-03-02T11:59:00Z",
  finding_id: "f1",
  incident_task_id: null,
};
const ROLLBACK = {
  observation_id: "o1",
  state: "proposed",
  blocked_reason: null,
  rollback_run_id: run(9),
  approval_page: `/#approval/p1/${run(9)}/approval`,
};
const LIST = "/api/v1/projects/p1/release-candidates";
const routes = (candidates, extra = {}) => ({
  [`GET ${LIST}`]: { json: { candidates } },
  ...extra,
});
const observed = routes(CANDIDATES, {
  [`GET /api/v1/projects/p1/runs/${run(2)}/observation`]: { json: { observation: OBSERVATION } },
  [`GET /api/v1/projects/p1/runs/${run(2)}/rollback`]: { json: { rollback: ROLLBACK } },
});
const content = (page) => page.locator(".content");
const tabs = (page) => page.getByRole("navigation", { name: "Deployment environments" });
const history = (page) => page.getByRole("region", { name: "Release history" });

test("two targets have a tab each with their own release history", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: observed });
  await page.goto("/#env");
  await expect(tabs(page).getByRole("link")).toHaveText(["Staging", "Production"]);
  await expect(tabs(page).getByRole("link", { name: "Staging" })).toHaveAttribute("aria-current", "page");
  await expect(history(page).locator(".row")).toHaveCount(2);
  const linked = history(page).getByRole("link", { name: /Export results/ });
  await expect(linked).toHaveAttribute("href", `#task/${TASKS[0].id}`);
  await expect(linked).toContainText("CL-2");
  await expect(linked).toContainText("Evidence complete");
  // A run of no loaded task is listed, but leads nowhere.
  await expect(history(page)).toContainText("Superseded");
  await expect(history(page).getByRole("link")).toHaveCount(1);
  await tabs(page).getByRole("link", { name: "Production" }).click();
  await expect(history(page).locator(".row")).toHaveCount(1);
  await expect(history(page)).toContainText("Collecting evidence");
  await expect(content(page)).toContainText("No smoke check yet");
  await expect(content(page)).toContainText("No observation yet");
});

test("the observation and rollback of the newest candidate of a target are shown", async ({ page }) => {
  const core = await mockCore(page, { tasks: TASKS, routes: observed });
  await page.goto("/#env/staging");
  const summary = page.getByRole("region", { name: "Deployment target" });
  await expect(summary).toContainText("sha256:222222222222");
  await expect(summary).toContainText("12 passed · 0 failed · 1 skipped");
  await expect(summary).toContainText("Finding");
  await expect(summary).toContainText("error_ratio");
  await expect(summary).toContainText("Rollback proposed");
  await expect(summary.getByRole("link", { name: "Review rollback" })).toHaveAttribute(
    "href",
    `#approval/p1/${run(9)}/approval`,
  );
  // Only the newest candidate of each target is asked about.
  expect(core.requested.filter((path) => path.includes(run(1)))).toEqual([]);
});

test("a project without releases says so and explains what is not available", async ({ page }) => {
  await mockCore(page, { routes: routes([]) });
  await page.goto("/#env");
  await expect(content(page)).toContainText("No release has reached an environment yet");
  await expect(page.getByRole("button", { name: "Environment settings" })).toBeDisabled();
  await expect(content(page)).toContainText("Targets are registered by the operator until T13");
  await expect(content(page)).toContainText("Needs cluster access (T21)");
  await expect(page.getByRole("button", { name: "Run inspection" })).toBeDisabled();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("no fixture resource is shown and no demo API is called", async ({ page }) => {
  const core = await mockCore(page, { tasks: TASKS, routes: observed });
  await page.goto("/#env");
  await expect(history(page)).toContainText("Export results");
  await expect(content(page)).not.toContainText(
    /postgres|rabbitmq|cloudflared|grafana|simulat|apps-staging|apps-production|ref:\/\/|demo/i,
  );
  expect(core.requested.filter((path) => /^\/api\/(workspace|telemetry|integrations)/.test(path))).toEqual([]);
});

test("a failed release read is an error, not an empty environment", async ({ page }) => {
  await mockCore(page, {
    routes: { [`GET ${LIST}`]: { status: 500, json: { error: { code: "boom", message: "boom" } } } },
  });
  await page.goto("/#env");
  await expect(page.getByRole("alert")).toContainText("Could not load");
  await expect(content(page)).not.toContainText("No release has reached an environment yet");
});

test("a failed poll keeps the releases already read", async () => {
  let broken = false;
  const client = createClient({
    fetchImpl: async (path) => {
      if (broken) return new Response("{}", { status: 500 });
      if (path === LIST) return Response.json({ candidates: CANDIDATES.slice(0, 1) });
      return Response.json({ error: { code: "run_not_found" } }, { status: 404 });
    },
  });
  const ctx = { client, view: { page: "env", projectId: "p1" } };
  const first = {};
  await slice.load(ctx, first);
  expect(first.releases.newest.production).toEqual({ observation: null, rollback: null });
  broken = true;
  const second = {};
  await expect(slice.load(ctx, second)).rejects.toThrow();
  expect(second.releases).toEqual(first.releases);
});
