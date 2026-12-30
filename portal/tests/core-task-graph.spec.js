import { test, expect } from "@playwright/test";
import { mockCore, task } from "./core-mock.js";
import { GRAPH, ATTEMPTS, ARTIFACTS, RUN_ID } from "./core-task-graph.data.js";

// The Task screen of production shows the run of the task (project `prototype`). Every answer is mocked.
const RUN = { id: RUN_ID, status: "running", status_reason: null, workflow_revision: 4 };
const TASK = task(1, { state: "running", latest_run: RUN, title: "Export results" });
const base = `GET /api/v1/projects/p1/runs/${RUN_ID}`;
const ROUTES = {
  [`${base}/graph`]: { json: GRAPH },
  [`${base}/attempts`]: { json: { attempts: ATTEMPTS } },
  [`${base}/artifacts`]: { json: { artifacts: ARTIFACTS } },
};

async function open(page, { tasks = [TASK], routes = ROUTES, node = "" } = {}) {
  const core = await mockCore(page, { tasks, routes });
  await page.goto(`/#task/${tasks[0].id}${node}`);
  return core;
}
const graphNode = (page, name) => page.locator(".graph button.node", { hasText: name });
const inspector = (page) => page.locator(".twocol section").first();

test("the graph shows each step of the run with its state", async ({ page }) => {
  await open(page);
  await expect(page.locator(".graph button.node")).toHaveCount(4);
  await expect(graphNode(page, "Build")).toHaveClass(/done/);
  await expect(graphNode(page, "Review")).toHaveClass(/active/);
  await expect(graphNode(page, "Approve")).toHaveClass(/approval/);
  await expect(graphNode(page, "Deploy")).toHaveClass(/waiting/);
  // The step that needs attention is selected.
  await expect(graphNode(page, "Review")).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByRole("link", { name: /Open run graph/ })).toHaveAttribute("href", `#poc/p1/run/${RUN_ID}`);
});

test("the inspector shows the chosen block and links its artifacts", async ({ page }) => {
  await open(page);
  await graphNode(page, "Build").click();
  await expect(page).toHaveURL(/\/build$/);
  await expect(inspector(page).getByRole("heading", { level: 2, name: "Build" })).toBeVisible();
  await expect(inspector(page)).toContainText("Developer");
  await expect(inspector(page)).toContainText("Attempt 2");
  await expect(inspector(page).getByRole("link", { name: "diff.patch" })).toHaveAttribute(
    "href",
    "/api/v1/projects/p1/artifacts/a1",
  );
  await expect(inspector(page)).toContainText("2.0 KB");
  await graphNode(page, "Review").click();
  await expect(inspector(page)).toContainText("Artifacts appear when this step runs");
});

test("the history lists every attempt start and finish, newest first", async ({ page }) => {
  await open(page);
  const entries = page.locator(".list .entry");
  await expect(entries).toHaveCount(5);
  await expect(entries.first()).toContainText("Attempt 1 started");
  await expect(entries.first()).toContainText("Review · worker-1");
  await expect(entries.last()).toContainText("Build");
  await expect(page.locator(".list")).toContainText("Attempt 2 succeeded");
});

test("an approval step links to the approval page, and nothing simulates the run", async ({ page }) => {
  await open(page, { node: "/approve" });
  await expect(inspector(page).getByRole("link", { name: /Open approval/ })).toHaveAttribute(
    "href",
    `#approval/p1/${RUN_ID}/approve`,
  );
  await expect(page.getByRole("button", { name: /Finish|Simulate|Ask for|Auto|Run to|Approve production/ })).toHaveCount(0);
  await expect(page.locator(".content")).not.toContainText("$0.000");
});

test("a task without a run says so and reads no run", async ({ page }) => {
  const core = await open(page, { tasks: [task(2)] });
  await expect(page.getByText("This task has no run yet")).toBeVisible();
  await expect(page.locator(".graph")).toHaveCount(0);
  expect(core.requested.filter((path) => path.includes("/runs/"))).toEqual([]);
});

test("a failed run read is reported, not filled in", async ({ page }) => {
  await open(page, { routes: {} });
  await expect(page.getByRole("alert")).toContainText("Could not load");
  await expect(page.getByText("The run is not loaded")).toBeVisible();
  await expect(page.locator(".graph")).toHaveCount(0);
});
