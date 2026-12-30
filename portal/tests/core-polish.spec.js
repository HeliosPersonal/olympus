import { test, expect } from "@playwright/test";
import { MEMBER, mockCore, task } from "./core-mock.js";
import { GRAPH, ATTEMPTS, ARTIFACTS, RUN_ID } from "./core-task-graph.data.js";

// The production leftovers of the demo shell (project `prototype`). Every answer is mocked.
const P = "/api/v1/projects/p1";
const BRIEF = { schema_version: 1, expected_result: "It greets", acceptance_criteria: ["Names the operator"], notes: "Type: feature" };
const OBSERVER = { ...MEMBER, member: { ...MEMBER.member, role: "observer" } };
const content = (page) => page.locator(".content");

for (const [session, role] of [[MEMBER, "Owner"], [OBSERVER, "Observer"]]) {
  test(`the sidebar footer names the role ${role}`, async ({ page }) => {
    await mockCore(page, { session });
    await page.goto("/");
    await expect(page.locator("aside footer small")).toHaveText(role);
  });
}

test("the project name fits the sidebar selector", async ({ page }) => {
  await mockCore(page);
  await page.goto("/");
  const select = page.locator("aside").getByRole("combobox", { name: "Project" });
  await expect(select).toHaveValue("p1");
  const spare = await select.evaluate((el) => {
    const style = getComputedStyle(el);
    const text = document.createElement("canvas").getContext("2d");
    text.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    // The native arrow takes about 18px.
    return el.clientWidth - text.measureText(el.selectedOptions[0].text).width - 18;
  });
  expect(spare).toBeGreaterThanOrEqual(0);
});

test("the brief header shows the type and priority", async ({ page }) => {
  const queued = task(2, { state: "backlog", brief: BRIEF, priority: 1 });
  await mockCore(page, { tasks: [queued] });
  await page.goto(`/#task/${queued.id}`);
  await expect(content(page).locator(".brief > small")).toHaveText("Feature · Priority / high");
  await expect(content(page).getByRole("heading", { name: "Desired outcome" })).toBeVisible();
  await expect(page.getByRole("link", { name: /Open in Tasks/ })).toHaveCount(0);
});

test("the owner edits the brief on the task screen", async ({ page }) => {
  const queued = task(2, { state: "backlog", brief: BRIEF, revision: 3 });
  const tasks = [queued];
  const core = await mockCore(page, {
    tasks,
    routes: {
      [`POST ${P}/tasks/${queued.id}/edit`]: (route) => {
        const { brief } = route.request().postDataJSON();
        tasks[0] = { ...queued, revision: 4, brief };
        return route.fulfill({ json: { task: tasks[0] } });
      },
    },
  });
  await page.goto(`/#task/${queued.id}`);
  await page.getByRole("button", { name: "Edit brief" }).click();
  await page.getByLabel("Desired outcome").fill("It waves");
  await page.getByLabel("Acceptance criteria").fill("One\n\nTwo");
  await page.getByRole("button", { name: "Save brief" }).click();
  await expect(content(page).locator(".brief")).toContainText("It waves");
  await expect(page.getByLabel("Desired outcome")).toHaveCount(0);
  expect(core.posts).toEqual([
    {
      path: `${P}/tasks/${queued.id}/edit`,
      csrf: "csrf",
      body: {
        expected_revision: 3,
        title: "Task number 2",
        brief: { ...BRIEF, expected_result: "It waves", acceptance_criteria: ["One", "Two"] },
      },
    },
  ]);
});

test("a draft without a brief offers the fields, and a refused save keeps the text", async ({ page }) => {
  const draft = task(1);
  await mockCore(page, {
    tasks: [draft],
    routes: {
      [`POST ${P}/tasks/${draft.id}/edit`]: {
        status: 409,
        json: { error: { code: "stale_task_revision", message: "stale task revision" } },
      },
    },
  });
  await page.goto(`/#task/${draft.id}`);
  await page.getByLabel("Expected result").fill("Kept");
  await page.getByLabel("Acceptance criteria").fill("Also kept");
  await page.getByRole("button", { name: "Save brief" }).click();
  await expect(page.getByRole("alert")).toContainText("stale task revision");
  await expect(page.getByLabel("Expected result")).toHaveValue("Kept");
});

for (const [name, over, session] of [
  ["an observer", { state: "backlog" }, OBSERVER],
  ["a task that left the queue", { state: "done", queueable: false }, MEMBER],
]) {
  test(`${name} reads the brief and cannot edit it`, async ({ page }) => {
    const item = task(2, { brief: BRIEF, ...over });
    await mockCore(page, { tasks: [item], session });
    await page.goto(`/#task/${item.id}`);
    await expect(content(page)).toContainText("It greets");
    await expect(page.getByRole("button", { name: "Edit brief" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Save brief" })).toHaveCount(0);
  });
}

const RUN = { id: RUN_ID, status: "running", status_reason: null, workflow_revision: 4 };
const RUNNING = task(1, { state: "running", latest_run: RUN, cost_usd_micros: 1250000 });
const base = `GET ${P}/runs/${RUN_ID}`;
const ROUTES = {
  [`${base}/graph`]: { json: GRAPH },
  [`${base}/attempts`]: { json: { attempts: ATTEMPTS } },
  [`${base}/artifacts`]: { json: { artifacts: ARTIFACTS } },
  [base]: { json: { run: RUN, steps: [] } },
};

test("the overview draws the graph of the running task", async ({ page }) => {
  await mockCore(page, { tasks: [RUNNING], routes: ROUTES });
  await page.goto("/");
  await expect(page.locator(".pipeline .graph button.node")).toHaveCount(4);
});

test("the task metrics show the spend the core knows", async ({ page }) => {
  await mockCore(page, { tasks: [RUNNING], routes: ROUTES });
  await page.goto(`/#task/${RUNNING.id}`);
  await expect(page.locator(".twocol section").nth(1).locator("h2")).toHaveText("$1.250");
});
