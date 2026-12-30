import { test, expect } from "@playwright/test";
import { mockCore, task } from "./core-mock.js";

// Metrics, Overview spend and the task metrics on recorded attempt usage (project `prototype`).
const content = (page) => page.locator(".content");
const TASKS = [task(1, { state: "done", cost_usd_micros: 750000 }), task(2)];
const attempt = (n, over = {}) => ({
  attempt_id: "a" + n,
  run_id: "r1",
  task_id: TASKS[0].id,
  node_key: "build",
  role: "developer",
  model: "model-a",
  attempt_no: 1,
  started_at: "2026-03-01T10:00:00Z",
  finished_at: "2026-03-01T10:01:00Z",
  input_tokens: 1000,
  output_tokens: 500,
  estimate_usd_micros: 750000,
  ...over,
});
const UNKNOWN = { role: "reviewer", model: null, input_tokens: null, output_tokens: null, estimate_usd_micros: null };
const USAGE = "GET /api/v1/projects/p1/usage";

/** Answers by period and records the periods asked. */
const usage = (answers, asked = []) => ({
  [USAGE]: (route) => {
    const days = new URL(route.request().url()).searchParams.get("days");
    asked.push(days);
    return route.fulfill({ json: { attempts: answers[days] ?? [], truncated: false } });
  },
});

test("totals, unknown counts and both tables come from the recorded attempts", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: usage({ 7: [attempt(1), attempt(2, UNKNOWN)] }) });
  await page.goto("/#metrics");
  await expect(page.locator(".stat.mint strong")).toHaveText("$0.750");
  await expect(page.locator(".stat.mint small")).toHaveText("1 attempt with unknown cost");
  await expect(page.locator(".stat.purple strong")).toHaveText("1,500");
  await expect(page.locator(".stat.blue strong")).toHaveText("2 min");
  await expect(page.locator(".cost-line")).toHaveCount(2);
  await expect(page.locator(".cost-line").nth(1)).toContainText("unknown");
  await expect(page.locator(".metric-table tbody tr")).toHaveCount(1);
  await expect(page.locator(".metric-table tbody")).toContainText("Task number 1");
  await expect(content(page)).not.toContainText(/Simulat|demo/i);
});

test("the period asks the core again and an empty one says so", async ({ page }) => {
  const asked = [];
  await mockCore(page, { tasks: TASKS, routes: usage({ 7: [attempt(1)], 0: [attempt(1), attempt(3)] }, asked) });
  await page.goto("/#metrics");
  await expect(page.locator(".stat.mint strong")).toHaveText("$0.750");
  const period = page.getByRole("combobox", { name: "Reporting period" });
  await period.selectOption("0");
  await expect(page.locator(".stat.mint strong")).toHaveText("$1.500");
  await period.selectOption("1");
  await expect(content(page)).toContainText("No completed attempts in this period");
  expect([...new Set(asked)]).toEqual(["7", "0", "1"]);
});

test("the overview spend sums the recorded attempts and names the unknown ones", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: usage({ 0: [attempt(1), attempt(2, UNKNOWN)] }) });
  await page.goto("/");
  await expect(page.locator(".stat.mint strong")).toHaveText("$0.750");
  await expect(page.locator(".stat.mint small")).toHaveText("1 attempt with unknown cost");
});

test("the task metrics break the task's attempts down by role and model", async ({ page }) => {
  const elsewhere = attempt(3, { task_id: TASKS[1].id, role: "qa" });
  const answers = { 0: [attempt(1), elsewhere] };
  const run = { id: "r1", status: "succeeded", status_reason: null, workflow_revision: 1 };
  const item = { ...TASKS[0], latest_run: run };
  const graph = {
    run: { ...run, workflow_revision: 1 },
    graph: { nodes: [{ key: "build", kind: "agent", title: "Build", role: "developer" }], edges: [] },
    nodes: [],
  };
  const base = "GET /api/v1/projects/p1/runs/r1";
  await mockCore(page, {
    tasks: [item, TASKS[1]],
    routes: {
      ...usage(answers),
      [`${base}/graph`]: { json: graph },
      [`${base}/attempts`]: { json: { attempts: [] } },
      [`${base}/artifacts`]: { json: { artifacts: [] } },
    },
  });
  await page.goto(`/#task/${item.id}`);
  const panel = page.locator(".twocol section").nth(1);
  await expect(panel.locator(".usage")).toHaveCount(1);
  await expect(panel.locator(".usage")).toContainText("developer · model-a");
  await expect(panel.locator(".usage")).toContainText("$0.750");
  await expect(panel.locator(".usage")).toContainText("1500");
});

const truncated = (attempts) => ({ [USAGE]: { json: { attempts, truncated: true } } });

test("a truncated usage leaves the overview figure and its note about the board's tasks", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: truncated([attempt(1, { estimate_usd_micros: 100000 })]) });
  await page.goto("/");
  await expect(page.locator(".stat.mint strong")).toHaveText("$0.750");
  await expect(page.locator(".stat.mint small")).toHaveText("tasks on the board");
});

test("a task outside a truncated usage is not said to have no attempts", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: truncated([attempt(1, { task_id: "elsewhere" })]) });
  const run = { id: "r1", status: "succeeded", status_reason: null, workflow_revision: 1 };
  const item = { ...TASKS[0], latest_run: run };
  const graph = {
    run,
    graph: { nodes: [{ key: "build", kind: "agent", title: "Build", role: "developer" }], edges: [] },
    nodes: [],
  };
  const base = "**/api/v1/projects/p1/runs/r1";
  await page.route("**/api/v1/projects/p1/tasks", (route) => route.fulfill({ json: { tasks: [item] } }));
  await page.route(`${base}/graph`, (route) => route.fulfill({ json: graph }));
  await page.route(`${base}/attempts`, (route) => route.fulfill({ json: { attempts: [] } }));
  await page.route(`${base}/artifacts`, (route) => route.fulfill({ json: { artifacts: [] } }));
  await page.goto(`/#task/${item.id}`);
  const panel = page.locator(".twocol section").nth(1);
  await expect(panel).toContainText("None of the newest 1000 attempts belong to this task.");
  await expect(panel).not.toContainText("No completed attempts");
});

test("the repeat attempts card does not claim to count rework", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: usage({ 7: [attempt(1)] }) });
  await page.goto("/#metrics");
  await expect(page.locator(".stat.amber small")).toHaveText("retries of a step");
});
