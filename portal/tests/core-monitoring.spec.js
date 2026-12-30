import { test, expect } from "@playwright/test";
import { mockCore, PROJECTS } from "./core-mock.js";

// Release incidents in Monitoring (project `prototype`).
const incident = (n, over = {}) => ({
  id: `0000000${n}-aaaa-4000-8000-000000000000`,
  created_at: `2026-03-0${n}T10:00:00+00:00`,
  target: "production",
  namespace: "apps-production",
  deployment: "constant-learning",
  severity: "blocking",
  summary: `Release regression on production at generation ${n}: restarts`,
  signals: ["restarts"],
  run_id: `run-${n}`,
  run_task_id: "task-run",
  finding_id: `finding-${n}`,
  generation: n,
  image_digest: "sha256:" + String(n).repeat(64),
  source_sha: String(n).repeat(40),
  observation_status: "finding",
  task_id: "task-9",
  task_key: "CL-9",
  task_title: "Incident: production regression",
  suppressed_reason: null,
  ...over,
});
const INCIDENTS = [
  incident(2, { task_id: null, task_key: null, task_title: null, suppressed_reason: "open_incident_exists" }),
  incident(1, { target: "staging", summary: "Release regression on staging at generation 1: error_ratio", signals: ["error_ratio"] }),
];
const list = (incidents) => ({ "GET /api/v1/projects/p1/incidents": { json: { incidents } } });
const content = (page) => page.locator(".content");
const rows = (page) => content(page).locator('a.row[href^="#monitor/"]');

test("incidents are listed and filtered by environment", async ({ page }) => {
  const core = await mockCore(page, { routes: list(INCIDENTS) });
  await page.goto("/#monitor");
  await expect(rows(page)).toHaveCount(2);
  await expect(rows(page).first()).toContainText("generation 2");
  await expect(rows(page).first()).toContainText("apps-production/constant-learning");
  await expect(content(page)).toContainText("Needs OpenObserve access (T21)");
  await expect(page.getByRole("checkbox", { name: /Auto-triage/ })).toBeDisabled();
  await page.getByRole("combobox", { name: "Environment" }).selectOption("staging");
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText("staging");
  await expect(content(page)).not.toContainText(/Simulat|demo|-SIG-/i);
  expect(core.requested).not.toContain("/api/telemetry");
});

test("an incident opens its detail with the run and the task", async ({ page }) => {
  await mockCore(page, { routes: list(INCIDENTS) });
  await page.goto("/#monitor");
  await rows(page).nth(1).click();
  const detail = page.locator(".incident-detail");
  await expect(detail).toContainText("generation 1");
  await expect(detail).toContainText("error_ratio");
  await expect(detail).toContainText("sha256:" + "1".repeat(64));
  await expect(detail.getByRole("link", { name: /Release run/ })).toHaveAttribute("href", "#poc/p1/run/run-1");
  await expect(detail.getByRole("link", { name: /CL-9/ })).toHaveAttribute("href", "#task/task-9");
  await expect(detail).toContainText("Needs OpenObserve access (T21)");
  await expect(detail.getByRole("button")).toHaveCount(0);
});

test("a suppressed incident says why it has no task of its own", async ({ page }) => {
  await mockCore(page, { routes: list(INCIDENTS) });
  await page.goto("/#monitor/" + INCIDENTS[0].id);
  await expect(page.locator(".incident-detail")).toContainText("an incident task was already open");
});

test("a project without incidents says so", async ({ page }) => {
  await mockCore(page, { projects: PROJECTS });
  await page.goto("/#monitor");
  await expect(content(page)).toContainText("No incidents recorded");
  await expect(rows(page)).toHaveCount(0);
});

test("a failed read is reported and not shown as no incidents", async ({ page }) => {
  await mockCore(page, {
    routes: { "GET /api/v1/projects/p1/incidents": { status: 500, json: { error: { code: "internal_error", message: "internal_error" } } } },
  });
  await page.goto("/#monitor");
  await expect(page.getByRole("alert")).toContainText("Could not load");
  await expect(content(page)).not.toContainText("No incidents recorded");
});
