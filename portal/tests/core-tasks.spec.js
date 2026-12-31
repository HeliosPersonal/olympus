import { test, expect } from "@playwright/test";

// The Tasks screen of the signed-in production shell (project `prototype`). Every answer is mocked.
const MEMBER = {
  state: "member",
  member: { id: "m1", display_name: "Owner", role: "owner" },
  csrf_token: "csrf",
  auth_time: "2026-01-01T00:00:00Z",
  expires_at: "2030-01-01T00:00:00Z",
};
const BRIEF = { schema_version: 1, expected_result: "It greets", acceptance_criteria: ["Names the operator"], notes: "" };
const run = (status) => ({ id: `run-${status}`, status, status_reason: null, workflow_revision: 1 });
const task = (n, over) => ({
  id: `t${n}`,
  project_id: "p1",
  task_key: `T-${n}`,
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
const TASKS = [
  task(1),
  task(2, { state: "backlog", brief: BRIEF, priority: 1 }),
  task(3, { state: "running", brief: BRIEF, queueable: false, latest_run: run("running") }),
  task(4, { state: "cancelled", queueable: false }),
];

async function open(page, { tasks = TASKS, intake, posts = [] } = {}) {
  await page.addInitScript(() => localStorage.setItem("gf.locale", "en"));
  await page.route("**/api/session", (route) => route.fulfill({ status: 404, contentType: "text/html", body: "no" }));
  await page.route("**/api/v1/**", (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (request.method() === "POST") posts.push(path);
    if (path === "/api/v1/auth/session") return route.fulfill({ json: MEMBER });
    if (path === "/api/v1/projects") {
      return route.fulfill({ json: { projects: [{ id: "p1", slug: "cl", name: "Constant Learning" }] } });
    }
    if (path === "/api/v1/projects/p1/tasks") return route.fulfill({ json: { tasks } });
    if (path.endsWith("/source-revision")) return route.fulfill({ json: { source_revision: "a".repeat(40) } });
    if (path.endsWith("/intake") && intake) return route.fulfill({ json: intake });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not found" } } });
  });
  await page.goto("/#poc");
  await page.getByRole("radiogroup", { name: "Intake mode" }).waitFor();
}

const screen = (page) => page.getByRole("region", { name: "Task intake", exact: true });
const list = (page) => page.getByRole("list", { name: "Task list" });
const row = (page, key) => list(page).getByRole("button", { name: new RegExp(`^${key} `) });
const details = (page) => page.getByRole("region", { name: "Task details" });
const button = (scope, name) => scope.getByRole("button", { name, exact: true });

test("the screen is called Task intake in both languages", async ({ page }) => {
  await open(page);
  await expect(page.locator("aside").getByRole("link", { name: "Task intake", exact: true })).toBeVisible();
  await expect(screen(page).getByRole("heading", { level: 2, name: "Task intake" })).toBeVisible();
  await expect(page.getByText("Rust run")).toHaveCount(0);
  await page.getByRole("combobox", { name: "Language" }).selectOption("uk");
  await expect(page.locator("aside").getByRole("link", { name: "Прийом задач", exact: true })).toBeVisible();
  await expect(page.getByRole("region", { name: "Прийом задач", exact: true })).toBeVisible();
});

test("the new task card labels its fields and explains them", async ({ page }) => {
  await open(page, { tasks: [] });
  await expect(screen(page).getByRole("heading", { name: "New task" })).toBeVisible();
  await expect(screen(page).getByText("Task sentence", { exact: true })).toBeVisible();
  await expect(screen(page).getByText(/becomes the title of a draft/)).toBeVisible();
  await page.getByRole("radio", { name: "Free text", exact: true }).check();
  await expect(screen(page).getByText("Task description", { exact: true })).toBeVisible();
  await expect(screen(page).getByText(/write the brief yourself/)).toBeVisible();
  await expect(screen(page).getByText("No tasks in this project")).toBeVisible();
});

test("each row shows key, title, state and labelled priority, and no unlabelled control", async ({ page }) => {
  await open(page);
  await expect(list(page).getByRole("listitem")).toHaveCount(4);
  await expect(row(page, "T-2")).toContainText("Task number 2");
  await expect(row(page, "T-2")).toContainText("Backlog");
  await expect(row(page, "T-2")).toContainText("Priority 1");
  await expect(list(page).getByRole("combobox")).toHaveCount(0);
});

test("a draft says to fill in the brief and cannot be queued before that", async ({ page }) => {
  await open(page);
  await row(page, "T-1").click();
  await expect(details(page).getByText(/Next: write the brief/)).toBeVisible();
  await expect(button(details(page), "Queue T-1")).toBeDisabled();
  await expect(details(page).getByRole("combobox", { name: "Priority T-1" })).toBeVisible();
  await expect(details(page).getByText("Priority", { exact: true })).toBeVisible();
  await expect(details(page).getByLabel("Expected result T-1")).toBeVisible();
  // The server does accept a direct run for a draft, so it stays, with an explanation.
  await expect(button(details(page), "Start run")).toBeVisible();
  await expect(details(page).getByText(/without queueing/)).toBeVisible();
});

test("a queued task starts through the task start route", async ({ page }) => {
  const posts = [];
  await open(page, { posts });
  await row(page, "T-2").click();
  await expect(details(page).getByText(/Next: press Start run/)).toBeVisible();
  await button(details(page), "Start run").click();
  await expect.poll(() => posts).toContain("/api/v1/projects/p1/tasks/t2/start");
  expect(posts).not.toContain("/api/v1/projects/p1/runs");
});

test("a live run and a cancelled task offer no start", async ({ page }) => {
  await open(page);
  await row(page, "T-3").click();
  await expect(details(page).getByText(/A run is in progress/)).toBeVisible();
  await expect(button(details(page), "Start run")).toHaveCount(0);
  await row(page, "T-4").click();
  await expect(details(page).getByText(/cancelled and cannot be started/)).toBeVisible();
  await expect(button(details(page), "Start run")).toHaveCount(0);
  await expect(button(details(page), "Cancel T-4")).toHaveCount(0);
});

test("unsent brief text stays with its task", async ({ page }) => {
  await open(page);
  await row(page, "T-1").click();
  await details(page).getByLabel("Expected result T-1").fill("Kept while I look elsewhere");
  await row(page, "T-2").click();
  await expect(details(page).getByLabel("Expected result T-2")).toHaveValue("It greets");
  await row(page, "T-1").click();
  await expect(details(page).getByLabel("Expected result T-1")).toHaveValue("Kept while I look elsewhere");
});

test("a waiting analysis says the brief can be written by hand", async ({ page }) => {
  const intake = {
    status: "processing",
    source_text: "Monthly export",
    active_job: null,
    proposal: null,
    threads: [],
    changes: [],
  };
  await open(page, { tasks: [task(1)], intake });
  await expect(details(page).getByText("Preparing brief", { exact: true })).toBeVisible();
  await expect(details(page).getByText(/You do not have to wait: write the brief by hand/)).toBeVisible();
});

test("nested surfaces have their own tone", async ({ page }) => {
  await open(page);
  await row(page, "T-1").click();
  const tone = (locator) => locator.evaluate((el) => getComputedStyle(el).backgroundColor);
  const card = await tone(page.locator(".tasks-list-card"));
  for (const selector of [".tasks-list-card .tasks-row", ".tasks-next", ".tasks-brief"]) {
    const inner = await tone(page.locator(selector).first());
    expect(inner, selector).not.toBe(card);
    expect(inner, selector).not.toBe("rgba(0, 0, 0, 0)");
  }
});

test("details sit beside the list on a wide screen and below it on a narrow one", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 950 });
  await open(page);
  const listCard = page.locator(".tasks-list-card");
  let [a, b] = [await listCard.boundingBox(), await details(page).boundingBox()];
  expect(b.x).toBeGreaterThanOrEqual(a.x + a.width);
  await page.setViewportSize({ width: 390, height: 844 });
  [a, b] = [await listCard.boundingBox(), await details(page).boundingBox()];
  expect(b.y).toBeGreaterThanOrEqual(a.y + a.height);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});
