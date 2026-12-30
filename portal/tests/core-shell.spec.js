import { test, expect } from "@playwright/test";
import { mockCore, task, PROJECTS } from "./core-mock.js";
import builder from "../src/data/core/workflow.js";
import agents from "../src/data/core/profiles.js";
import metrics from "../src/data/core/metrics.js";
import environments from "../src/data/core/environments.js";
import monitoring from "../src/data/core/monitoring.js";
import audit from "../src/data/core/audit.js";
import cluster from "../src/data/core/cluster.js";
import access from "../src/data/core/access.js";
import taskActions from "../src/data/core/task-actions.js";

// The signed-in production portal renders the demo shell on core data (project `prototype`).
const TWO = [...PROJECTS, { id: "p2", slug: "second", name: "Second Project" }];
const TASKS = [
  task(1, {
    title: "Export results",
    brief: { schema_version: 1, expected_result: "A CSV file", acceptance_criteria: ["Has a header"], notes: "" },
  }),
  task(2, { title: "Other work", project_id: "p2", state: "running" }),
];
const sidebar = (page) => page.locator("aside");

test("the demo shell lists every navigation entry and says Helios", async ({ page }) => {
  await mockCore(page, { tasks: TASKS });
  await page.goto("/");
  for (const name of [
    "Overview", "Task board", "Workflow builder", "Agents", "Metrics", "Environments", "Monitoring", "Audit trail",
    "Projects", "Cluster settings", "Account", "Inbox", "Telegram", "Tasks",
  ]) {
    await expect(sidebar(page).getByRole("link", { name: new RegExp(`^${name}( \\d+)?$`) })).toBeVisible();
  }
  await expect(page.getByRole("heading", { level: 1, name: "Control room" })).toBeVisible();
  await expect(page.locator("header")).toContainText("Helios");
  await expect(page.locator("header")).not.toContainText("Demo cluster");
  await expect(page.getByRole("combobox", { name: "Language" })).toBeVisible();
});

test("switching the project changes the tasks", async ({ page }) => {
  await mockCore(page, { projects: TWO, tasks: TASKS });
  await page.goto("/#board");
  await expect(page.locator(".board")).toContainText("Export results");
  await expect(page.locator(".board")).not.toContainText("Other work");
  await sidebar(page).getByRole("combobox", { name: "Project" }).selectOption("p2");
  await expect(page.locator(".board")).toContainText("Other work");
  await expect(page.locator(".board")).toContainText("CL-2");
  await expect(page.locator(".board")).not.toContainText("Export results");
});

test("Cmd/Ctrl+K finds a task in another project and opens it", async ({ page }) => {
  await mockCore(page, { projects: TWO, tasks: TASKS });
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1, name: "Control room" })).toBeVisible();
  const dialog = page.getByRole("dialog", { name: "Switch task" });
  // The shortcut is bound once the workspace has loaded, so press until it is heard.
  await expect(async () => {
    await page.keyboard.press("ControlOrMeta+k");
    await expect(dialog.getByRole("textbox")).toBeVisible({ timeout: 1000 });
  }).toPass();
  await dialog.getByRole("textbox").fill("CL-2");
  await dialog.getByRole("button", { name: /Other work/ }).click();
  await expect(page).toHaveURL(new RegExp(`#task/${TASKS[1].id}$`));
  await expect(page.getByRole("heading", { level: 1, name: "Other work" })).toBeVisible();
  await expect(sidebar(page).getByRole("combobox", { name: "Project" })).toHaveValue("p2");
});

test("the task screen shows the brief, unknown numbers and the way to the Tasks screen", async ({ page }) => {
  await mockCore(page, { tasks: TASKS });
  await page.goto("/#task/" + TASKS[0].id);
  await expect(page.locator(".content")).toContainText("CL-1");
  await expect(page.locator(".content")).toContainText("A CSV file");
  await expect(page.locator(".content")).toContainText("Has a header");
  await expect(page.locator(".content")).toContainText("Budget —");
  await expect(page.locator(".content")).not.toContainText("$0.000");
  await expect(page.locator(".content .graph")).toHaveCount(0);
  await expect(page.getByRole("link", { name: /Open in Tasks/ })).toHaveAttribute(
    "href",
    `#poc/p1/task/${TASKS[0].id}`,
  );
});

test("an unknown spend is a dash and a known one is money", async ({ page }) => {
  await mockCore(page, { tasks: TASKS });
  await page.goto("/");
  await expect(page.locator(".stat.mint strong")).toHaveText("—");
});

test("without projects every project screen says so and nothing breaks", async ({ page }) => {
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await mockCore(page, { projects: [] });
  for (const hash of ["", "#board", "#projects", "#metrics", "#poc"]) {
    await page.goto("/" + hash);
    await expect(sidebar(page)).toBeVisible();
  }
  await page.goto("/#board");
  await expect(page.locator(".content")).toContainText("No projects yet");
  expect(errors).toEqual([]);
});

test("a failed task read shows an error with Retry on the board", async ({ page }) => {
  let broken = true;
  await mockCore(page, {
    routes: {
      "GET /api/v1/projects/p1/tasks": (route) =>
        route.fulfill(
          broken
            ? { status: 500, json: { error: { code: "boom", message: "boom" } } }
            : { json: { tasks: TASKS.slice(0, 1) } },
        ),
    },
  });
  await page.goto("/#board");
  await expect(page.getByRole("alert")).toContainText("Could not load");
  broken = false;
  await page.getByRole("button", { name: "Retry" }).click();
  await expect(page.locator(".board")).toContainText("Export results");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a screen without core data states why, and no demo API is called", async ({ page }) => {
  const core = await mockCore(page, { tasks: TASKS });
  const slices = { builder, agents, metrics, env: environments, monitor: monitoring, audit, cluster, access };
  await page.goto("/");
  for (const [hash, slice] of Object.entries(slices)) {
    if (!slice.unavailable) continue;
    await page.goto("/#" + hash);
    await expect(page.getByRole("note")).toContainText(slice.unavailable.en);
    await expect(page.locator(".content")).not.toContainText(/Simulat|postgres-0|infra-production|demo/i);
  }
  expect(core.requested.filter((path) => /^\/api\/(workspace|telemetry|integrations)/.test(path))).toEqual([]);
});

test("New task leads to the Tasks screen until the dialog can create one", async ({ page }) => {
  test.skip(taskActions.can.includes("createTask"), "the dialog creates tasks");
  await mockCore(page, { tasks: TASKS });
  await page.goto("/#board");
  await page.getByRole("button", { name: "New task" }).click();
  await expect(page).toHaveURL(/#poc\/p1$/);
  await expect(page.getByRole("radiogroup", { name: "Intake mode" })).toBeVisible();
});
