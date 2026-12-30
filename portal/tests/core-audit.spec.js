import { test, expect } from "@playwright/test";
import { mockCore, task } from "./core-mock.js";

// The Audit trail on the project's recorded events (project `prototype`).
const content = (page) => page.locator(".content");
const TASKS = [task(1, { title: "Export results" }), task(2, { title: "Import data" })];
const event = (n, over = {}) => ({
  id: "e" + n,
  time: `2026-03-0${n}T10:00:00.000001+00:00`,
  label: "workflow.step.claimed",
  actor: "orchestrator:w1",
  task_id: TASKS[0].id,
  node_key: "build",
  from: "ready",
  to: "claimed",
  ...over,
});
const NEWEST = [
  event(3, { label: "workflow.run.succeeded", node_key: null, from: null, to: null }),
  event(2, { task_id: TASKS[1].id }),
];
const OLDER = [event(1, { label: "task.lifecycle.changed", task_id: null, node_key: null, actor: "system" })];
const EVENTS = "GET /api/v1/projects/p1/events";

const events = {
  [EVENTS]: (route) => {
    const before = new URL(route.request().url()).searchParams.get("before");
    return route.fulfill({
      json: before
        ? { events: before === NEWEST[1].time ? OLDER : [], next_before: null }
        : { events: NEWEST, next_before: NEWEST[1].time },
    });
  },
};
const rows = (page) => page.locator(".auditrow");

test("events are listed, filtered and the older ones requested", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: events });
  await page.goto("/#audit");
  await expect(rows(page)).toHaveCount(2);
  await expect(rows(page).first()).toContainText("workflow.run.succeeded");
  await expect(rows(page).first()).toContainText("CL-1");
  await page.getByRole("button", { name: "Show older events" }).click();
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).last()).toContainText("Workspace");
  await expect(page.getByRole("button", { name: "Show older events" })).toHaveCount(0);
  await page.getByRole("textbox", { name: "Filter events" }).fill("CL-2");
  await expect(rows(page)).toHaveCount(1);
});

test("an event opens its record with the task and the status change", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: events });
  await page.goto("/#audit");
  await rows(page).nth(1).click();
  const record = page.locator(".evidence");
  await expect(record).toContainText("workflow.step.claimed");
  await expect(record).toContainText("orchestrator:w1");
  await expect(record).toContainText("ready → claimed");
  await record.getByRole("button", { name: /CL-2 \/ build/ }).click();
  await expect(page).toHaveURL(new RegExp("#task/" + TASKS[1].id));
});

test("a project without events says so and no demo wording is shown", async ({ page }) => {
  await mockCore(page, { tasks: TASKS });
  await page.goto("/#audit");
  await expect(content(page)).toContainText("No matching events");
  await expect(content(page)).not.toContainText(/Simulat|demo/i);
});

test("with older events left, counts and an empty filter speak of the loaded ones", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: events });
  await page.goto("/#audit");
  await expect(content(page)).toContainText("2 loaded");
  await page.getByRole("textbox", { name: "Filter events" }).fill("nothing like this");
  await expect(content(page)).toContainText("No match in the loaded events");
  await expect(content(page)).not.toContainText("No matching events");
});

test("a task link with no loaded events does not say the task has none", async ({ page }) => {
  await mockCore(page, { tasks: [...TASKS, task(3)], routes: events });
  await page.goto("/#audit/" + task(3).id);
  await expect(content(page)).toContainText("No match in the loaded events");
  await expect(content(page)).toContainText("0 loaded");
  await expect(page.getByRole("button", { name: "Show older events" })).toBeVisible();
});

test("once everything is loaded the count is of events", async ({ page }) => {
  await mockCore(page, { tasks: TASKS, routes: events });
  await page.goto("/#audit");
  await page.getByRole("button", { name: "Show older events" }).click();
  await expect(content(page)).toContainText("3 events");
});
