import { test, expect } from "@playwright/test";
import { MEMBER, mockCore, task } from "./core-mock.js";

// Creating and controlling tasks from the demo screens (project `prototype`). Every answer is mocked.
const BRIEF = { schema_version: 1, expected_result: "It greets", acceptance_criteria: ["Names the operator"], notes: "" };
const P = "/api/v1/projects/p1";
const failure = (status, code, message) => ({ status, json: { error: { code, message } } });
const path = (t, tail = "") => `${P}/tasks/${t.id}${tail}`;
const run = (status) => ({ id: "r1", status, status_reason: null, workflow_revision: 1 });
const detail = (status, steps) => ({ run: { id: "r1", status, status_reason: null }, steps });
const step = (node_key, status) => ({ id: node_key, node_key, node_kind: "agent", iteration: 1, status, status_reason: null });
const button = (page, name) => page.getByRole("button", { name, exact: true });

async function fill(page) {
  await page.getByRole("button", { name: "New task" }).click();
  const dialog = page.getByRole("dialog", { name: "New task" });
  await dialog.getByRole("button", { name: "Bug fix" }).click();
  await dialog.getByLabel("Title").fill("Export fails");
  await dialog.getByLabel("Steps to reproduce").fill("Press export");
  await dialog.getByLabel("Expected vs. actual result").fill("A file\n\nHas rows");
  return dialog;
}

test("the dialog creates a draft and saves its brief", async ({ page }) => {
  const tasks = [];
  const created = task(7, { title: "Export fails" });
  const core = await mockCore(page, {
    tasks,
    routes: {
      [`POST ${P}/tasks`]: (route) => {
        tasks.push(created);
        return route.fulfill({ status: 201, json: { task: created } });
      },
      [`POST ${path(created, "/edit")}`]: { json: { task: { ...created, revision: 2 } } },
    },
  });
  await page.goto("/#board");
  const dialog = await fill(page);
  await expect(dialog.getByLabel("Budget, USD")).toBeDisabled();
  await expect(dialog.getByText(/budget is not saved yet/i)).toBeVisible();
  await page.screenshot({ path: "/tmp/olyshot/t3-dialog.png" });
  await dialog.getByRole("button", { name: "Create task" }).click();
  await expect(page).toHaveURL(new RegExp(`#task/${created.id}$`));
  await expect(page.getByRole("heading", { level: 1, name: "Export fails" })).toBeVisible();
  expect(core.posts).toEqual([
    { path: `${P}/tasks`, csrf: "csrf", body: { title: "Export fails" } },
    {
      path: path(created, "/edit"),
      csrf: "csrf",
      body: {
        expected_revision: 1,
        title: "Export fails",
        brief: {
          schema_version: 1,
          expected_result: "Press export",
          acceptance_criteria: ["A file", "Has rows"],
          notes: "Type: bug",
        },
      },
    },
  ]);
});

test("a refused edit keeps the draft, shows the error and does not create twice", async ({ page }) => {
  const created = task(7);
  let edits = 0;
  const core = await mockCore(page, {
    routes: {
      [`POST ${P}/tasks`]: { status: 201, json: { task: created } },
      [`POST ${path(created, "/edit")}`]: (route) =>
        route.fulfill(
          edits++ ? { json: { task: created } } : failure(409, "stale_task_revision", "stale task revision"),
        ),
    },
  });
  await page.goto("/#board");
  const dialog = await fill(page);
  await dialog.getByRole("button", { name: "Create task" }).click();
  await expect(dialog.getByRole("alert")).toContainText("stale task revision");
  await expect(dialog.getByRole("alert")).toContainText("draft");
  await dialog.getByRole("button", { name: "Create task" }).click();
  await expect(dialog).toHaveCount(0);
  expect(core.posts.filter((p) => p.path === `${P}/tasks`)).toHaveLength(1);
});

test("a draft is queued with the chosen priority", async ({ page }) => {
  const draft = task(1, { brief: BRIEF });
  const core = await mockCore(page, {
    tasks: [draft],
    routes: { [`POST ${path(draft, "/queue")}`]: { json: { task: draft } } },
  });
  await page.goto(`/#task/${draft.id}`);
  await expect(button(page, "Start")).toHaveCount(0);
  await page.getByRole("combobox", { name: "Priority" }).selectOption("high");
  await page.screenshot({ path: "/tmp/olyshot/t3-draft.png" });
  await button(page, "Queue").click();
  await expect.poll(() => core.posts).toEqual([
    { path: path(draft, "/queue"), csrf: "csrf", body: { priority: 1 } },
  ]);
});

test("a task without a brief cannot be queued and says why", async ({ page }) => {
  const draft = task(1);
  await mockCore(page, { tasks: [draft] });
  await page.goto(`/#task/${draft.id}`);
  await expect(button(page, "Queue")).toBeDisabled();
  await expect(page.getByText(/brief is needed/i)).toBeVisible();
});

test("a queued task starts with the source revision and an idempotency key", async ({ page }) => {
  const queued = task(2, { state: "backlog", brief: BRIEF, revision: 3 });
  const keys = [];
  const core = await mockCore(page, {
    tasks: [queued],
    routes: {
      [`GET ${P}/source-revision`]: { json: { source_revision: "a".repeat(40) } },
      [`POST ${path(queued, "/start")}`]: (route) => {
        keys.push(route.request().headers()["idempotency-key"]);
        return route.fulfill({ status: 202, json: { run: { id: "r1" }, steps: [], replayed: false } });
      },
    },
  });
  await page.goto(`/#task/${queued.id}`);
  await button(page, "Start").click();
  await expect.poll(() => core.posts).toEqual([
    {
      path: path(queued, "/start"),
      csrf: "csrf",
      body: { expected_task_revision: 3, source_revision: "a".repeat(40) },
    },
  ]);
  expect(keys[0]).toMatch(/^[0-9a-f-]{36}$/);
});

test("an unavailable source revision is shown and nothing is started", async ({ page }) => {
  const queued = task(2, { state: "backlog", brief: BRIEF });
  const core = await mockCore(page, {
    tasks: [queued],
    routes: {
      [`GET ${P}/source-revision`]: failure(503, "source_revision_unavailable", "the source revision is unavailable"),
    },
  });
  await page.goto(`/#task/${queued.id}`);
  await button(page, "Start").click();
  await expect(page.getByRole("alert")).toContainText("the source revision is unavailable");
  expect(core.posts).toEqual([]);
});

for (const [code, message] of [
  ["run_already_active", "a run of the task is live"],
  ["stale_task_revision", "stale task revision"],
]) {
  test(`a refused cancel shows ${code}`, async ({ page }) => {
    const queued = task(2, { state: "backlog", brief: BRIEF });
    const core = await mockCore(page, {
      tasks: [queued],
      routes: { [`POST ${path(queued, "/cancel")}`]: failure(409, code, message) },
    });
    await page.goto(`/#task/${queued.id}`);
    await button(page, "Cancel task").click();
    await expect(page.getByRole("alert")).toContainText(message);
    expect(core.posts).toEqual([{ path: path(queued, "/cancel"), csrf: "csrf", body: {} }]);
  });
}

test("a failed step can be rerun", async ({ page }) => {
  const blocked = task(3, { state: "blocked", brief: BRIEF, queueable: false, latest_run: run("failed") });
  const core = await mockCore(page, {
    tasks: [blocked],
    routes: {
      [`GET ${P}/runs/r1`]: { json: detail("failed", [step("plan", "succeeded"), step("build", "failed")]) },
      [`POST ${P}/runs/r1/rerun`]: { status: 202, json: { run_id: "r1", step_id: "s2", iteration: 2 } },
    },
  });
  await page.goto(`/#task/${blocked.id}`);
  await expect(button(page, "Rerun from plan")).toHaveCount(0);
  await page.screenshot({ path: "/tmp/olyshot/t3-rerun.png" });
  await button(page, "Rerun from build").click();
  await expect.poll(() => core.posts).toEqual([
    { path: `${P}/runs/r1/rerun`, csrf: "csrf", body: { node_key: "build" } },
  ]);
});

test("a live run offers no queue, start or cancel", async ({ page }) => {
  const running = task(4, { state: "running", brief: BRIEF, queueable: false, latest_run: run("running") });
  await mockCore(page, {
    tasks: [running],
    routes: { [`GET ${P}/runs/r1`]: { json: detail("running", [step("build", "running")]) } },
  });
  await page.goto(`/#task/${running.id}`);
  await expect(page.getByRole("heading", { level: 1, name: "Task number 4" })).toBeVisible();
  for (const name of ["Queue", "Start", "Cancel task"]) await expect(button(page, name)).toHaveCount(0);
});

test("an observer sees no task control", async ({ page }) => {
  const queued = task(2, { state: "backlog", brief: BRIEF });
  await mockCore(page, {
    tasks: [queued],
    session: { ...MEMBER, member: { ...MEMBER.member, role: "observer" } },
  });
  await page.goto(`/#task/${queued.id}`);
  await expect(page.getByRole("heading", { level: 1, name: "Task number 2" })).toBeVisible();
  for (const name of ["Queue", "Start", "Cancel task", "New task"]) await expect(button(page, name)).toHaveCount(0);
});
