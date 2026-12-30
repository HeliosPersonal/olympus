import { test, expect } from "@playwright/test";
import { MEMBER, mockCore, task } from "./core-mock.js";

// AC-17: the owner saves a task's limit from the demo screens. Every answer is mocked.
const P = "/api/v1/projects/p1";
const button = (page, name) => page.getByRole("button", { name, exact: true });

/** A budget route that stores what it was sent, as the core does. */
function budgeted(item, over = {}) {
  const tasks = [item];
  return {
    tasks,
    routes: {
      [`POST ${P}/tasks/${item.id}/budget`]: (route) => {
        tasks[0] = { ...tasks[0], budget_usd_micros: route.request().postDataJSON().budget_usd_micros };
        return route.fulfill({ json: { task: tasks[0] } });
      },
    },
    ...over,
  };
}

test("the dialog saves the limit and the task shows it", async ({ page }) => {
  const item = task(1, { budget_usd_micros: null });
  const core = await mockCore(page, budgeted(item));
  await page.goto(`/#task/${item.id}`);
  await expect(page.getByText("Budget —")).toBeVisible();
  await button(page, "Change budget").click();
  await page.getByLabel("Budget, USD").fill("2.5");
  await expect(page.getByText(/does not stop a run/i)).toBeVisible();
  await button(page, "Save").click();
  await expect(page.getByText("Budget $2.500")).toBeVisible();
  await expect(page.getByLabel("Budget, USD")).toHaveCount(0);
  expect(core.posts).toEqual([
    { path: `${P}/tasks/${item.id}/budget`, csrf: "csrf", body: { budget_usd_micros: 2500000 } },
  ]);
});

test("a saved limit can be removed", async ({ page }) => {
  const item = task(1, { budget_usd_micros: 1000000 });
  const core = await mockCore(page, budgeted(item));
  await page.goto(`/#task/${item.id}`);
  await expect(page.getByText("Budget $1.000")).toBeVisible();
  await button(page, "Change budget").click();
  await expect(page.getByLabel("Budget, USD")).toHaveValue("1");
  await button(page, "Remove limit").click();
  await expect(page.getByText("Budget —")).toBeVisible();
  expect(core.posts[0].body).toEqual({ budget_usd_micros: null });
});

test("a refused limit keeps the dialog open with the reason", async ({ page }) => {
  const item = task(1);
  await mockCore(page, {
    tasks: [item],
    routes: {
      [`POST ${P}/tasks/${item.id}/budget`]: {
        status: 409,
        json: { error: { code: "task_cancelled", message: "task cancelled" } },
      },
    },
  });
  await page.goto(`/#task/${item.id}`);
  await button(page, "Change budget").click();
  await page.getByLabel("Budget, USD").fill("2");
  await button(page, "Save").click();
  await expect(page.locator(".dialog").getByText("task cancelled")).toBeVisible();
});

test("an observer sees the limit and cannot change it", async ({ page }) => {
  const item = task(1, { budget_usd_micros: 1000000 });
  await mockCore(page, {
    tasks: [item],
    session: { ...MEMBER, member: { ...MEMBER.member, role: "observer" } },
  });
  await page.goto(`/#task/${item.id}`);
  await expect(page.getByText("Budget $1.000")).toBeVisible();
  await expect(button(page, "Change budget")).toHaveCount(0);
});

test("the New task dialog saves the limit of the new task", async ({ page }) => {
  const created = task(7, { title: "Export fails" });
  const tasks = [];
  const core = await mockCore(page, {
    tasks,
    routes: {
      [`POST ${P}/tasks`]: (route) => {
        tasks.push(created);
        return route.fulfill({ status: 201, json: { task: created } });
      },
      [`POST ${P}/tasks/${created.id}/budget`]: { json: { task: created } },
      [`POST ${P}/tasks/${created.id}/edit`]: { json: { task: { ...created, revision: 2 } } },
    },
  });
  await page.goto("/#board");
  await page.getByRole("button", { name: "New task" }).click();
  const dialog = page.getByRole("dialog", { name: "New task" });
  await dialog.getByRole("button", { name: "Bug fix" }).click();
  await dialog.getByLabel("Title").fill("Export fails");
  await dialog.getByLabel("Steps to reproduce").fill("Press export");
  await dialog.getByLabel("Expected vs. actual result").fill("A file");
  await dialog.getByLabel("Budget, USD").fill("0.75");
  await dialog.getByRole("button", { name: "Create task" }).click();
  await expect(dialog).toHaveCount(0);
  expect(core.posts.map((p) => p.path)).toEqual([
    `${P}/tasks`,
    `${P}/tasks/${created.id}/budget`,
    `${P}/tasks/${created.id}/edit`,
  ]);
  expect(core.posts[1].body).toEqual({ budget_usd_micros: 750000 });
});
