import { test, expect } from "@playwright/test";

const CONTROL = "http://127.0.0.1:4181";
const ORIGIN = "http://127.0.0.1:4173";
const FIXTURE_SOURCE_REVISION = "0123456789abcdef0123456789abcdef01234567";

test.setTimeout(120000);

let seed;

async function control(path, method = "GET", body) {
  const response = await fetch(`${CONTROL}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  expect(response.ok, `${method} ${path} -> ${response.status} ${text}`).toBe(true);
  return text ? JSON.parse(text) : null;
}

const setIdentity = (subject) => control("/identity", "POST", { subject });

test.beforeEach(async ({ page }) => {
  seed = await control("/reset", "POST");
  await setIdentity("owner-sub");
  await page.addInitScript(() => localStorage.setItem("gf.locale", "en"));
});

async function openPoc(page) {
  const hash = `#poc/${seed.project_main}`;
  await page.goto("/");
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page.locator("aside")).toBeVisible();
  await page.evaluate((h) => {
    window.location.hash = h;
  }, hash);
  const signIn = page.getByRole("link", { name: "Sign in", exact: true });
  const start = page.getByRole("button", { name: "Start run" });
  await expect(signIn.or(start)).toBeVisible();
  if (await signIn.isVisible()) {
    await signIn.click();
    await page.waitForURL(/#poc/);
    const demo = page.getByRole("button", { name: "Sign in", exact: true });
    if (await demo.isVisible().catch(() => false)) await demo.click();
    await page.evaluate((h) => {
      window.location.hash = h;
    }, hash);
  }
  await expect(start).toBeVisible();
}

const backlog = (page) => page.getByRole("list", { name: "Backlog" });
const items = (page) => backlog(page).getByRole("listitem");
// The row text may join the key to the title, so the key ends where the digits end.
const item = (page, key) => items(page).filter({ hasText: new RegExp(`${key}(?!\\d)`) });
const button = (scope, name) => scope.getByRole("button", { name, exact: true });
const table = (page) => page.getByRole("table");
const stepRow = (page, node, iteration) =>
  table(page)
    .getByRole("row")
    .filter({ has: page.getByRole("cell", { name: node, exact: true }) })
    .filter({ has: page.getByRole("cell", { name: String(iteration), exact: true }) });

// What the row shows outside its controls.
const rowText = (row) =>
  row.evaluate((li) => {
    const copy = li.cloneNode(true);
    copy.querySelectorAll("select, button, label").forEach((el) => el.remove());
    return copy.textContent;
  });

const posted = (page, path) =>
  page.waitForResponse((r) => path.test(new URL(r.url()).pathname) && r.request().method() === "POST");

async function startRun(page) {
  const created = posted(page, /\/projects\/[^/]+\/runs$/);
  await page.getByRole("button", { name: "Start run" }).click();
  const response = await created;
  expect(response.status()).toBe(201);
  await expect(table(page).locator("tbody tr")).toHaveCount(10);
  return (await response.json()).run.id;
}

async function advance(runId, node, result) {
  await control("/advance", "POST", { run_id: runId, node_key: node, result });
}

test("quick_intake_creates_draft_and_queues", async ({ page }) => {
  await openPoc(page);
  const sentence = page.getByRole("textbox", { name: "Task sentence" });
  await expect(sentence).toBeVisible();

  const created = posted(page, /\/tasks$/);
  await sentence.fill("Add dark mode toggle");
  await button(page, "Create draft").click();
  const response = await created;
  expect(response.status()).toBe(201);
  const task = (await response.json()).task;
  const row = item(page, "T-3");
  await expect(row).toContainText("Add dark mode toggle");
  await expect(row).toContainText("Draft");
  await expect(button(row, "Cancel T-3")).toBeVisible();
  await expect(button(row, "Start T-3")).toHaveCount(0);

  const session = await (await page.request.get("/api/v1/auth/session")).json();
  const edited = await page.request.post(
    `/api/v1/projects/${seed.project_main}/tasks/${task.id}/edit`,
    {
      headers: { "X-CSRF-Token": session.csrf_token, Origin: ORIGIN },
      data: {
        expected_revision: 1,
        title: "Add dark mode toggle",
        brief: {
          schema_version: 1,
          expected_result: "The portal can switch theme",
          acceptance_criteria: ["A toggle switches the theme"],
          notes: "",
        },
      },
    },
  );
  expect(edited.status()).toBe(200);

  const queued = posted(page, /\/tasks\/[^/]+\/queue$/);
  await row.getByRole("combobox").selectOption("1");
  await button(row, "Queue T-3").click();
  const queueResponse = await queued;
  expect(queueResponse.status()).toBe(200);
  expect(queueResponse.request().postDataJSON().priority).toBe(1);
  await expect(row).toContainText("Backlog");
  await expect.poll(() => rowText(row)).toMatch(/(?<![\d-])1(?!\d)/);
  await expect(items(page).first()).toContainText("Add dark mode toggle");

  const started = posted(page, /\/tasks\/[^/]+\/start$/);
  await button(row, "Start T-3").click();
  const startResponse = await started;
  expect(startResponse.status()).toBe(201);
  const request = startResponse.request();
  expect(request.postDataJSON().source_revision).toBe(FIXTURE_SOURCE_REVISION);
  expect(request.headers()["idempotency-key"]).toBeTruthy();
  await expect(page.getByRole("heading", { name: "T-3 Add dark mode toggle" })).toBeVisible();
  await expect(table(page).locator("tbody tr")).toHaveCount(10);
  await expect(row).toContainText("Running");
});

test("backlog_filter_and_search", async ({ page }) => {
  await openPoc(page);
  const state = page.getByRole("combobox", { name: "State filter" });
  const search = page.getByRole("textbox", { name: "Search titles" }).or(
    page.getByRole("searchbox", { name: "Search titles" }),
  );
  await expect(state).toBeVisible();
  await expect(state.locator("option")).toHaveText([
    "All",
    "Draft",
    "Backlog",
    "Running",
    "Blocked",
    "Ready for release",
    "Done",
    "Cancelled",
  ]);
  await expect(items(page)).toHaveCount(2);

  await state.selectOption({ label: "Blocked" });
  await expect(items(page)).toHaveCount(1);
  await expect(item(page, "T-2")).toBeVisible();
  await state.selectOption({ label: "Draft" });
  await expect(item(page, "T-1")).toBeVisible();
  await expect(items(page)).toHaveCount(1);
  await state.selectOption({ label: "Running" });
  await expect(items(page)).toHaveCount(0);
  await state.selectOption({ label: "All" });
  await expect(items(page)).toHaveCount(2);

  await search.fill("BLOCKED");
  await expect(items(page)).toHaveCount(1);
  await expect(item(page, "T-2")).toBeVisible();
  await search.fill("t-1");
  await expect(item(page, "T-1")).toBeVisible();
  await expect(items(page)).toHaveCount(1);
  await search.fill("");
  await expect(items(page)).toHaveCount(2);
});

test("cancel_run_from_portal", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  const cancel = button(page, "Cancel run");
  await expect(cancel).toBeVisible();

  const cancelled = posted(page, new RegExp(`/runs/${runId}/cancel$`));
  await cancel.click();
  const response = await cancelled;
  expect(response.status()).toBe(202);
  expect(response.request().postDataJSON()).toEqual({ reason: "Cancelled from the portal" });
  await expect(page.locator(".poc-run").getByText("latest run: cancelled")).toBeVisible();
  await expect(cancel).toHaveCount(0);
});

test("rerun_failed_step_from_portal", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await advance(runId, "context", "failed");
  const failed = stepRow(page, "context", 0);
  await expect(failed).toContainText("failed");
  await expect(button(failed, "Rerun context")).toBeVisible();
  await expect(table(page).getByRole("columnheader", { name: "Actions", exact: true })).toBeVisible();
  await expect(page.locator(".poc-run").getByText("latest run: failed")).toBeVisible();

  const reran = posted(page, new RegExp(`/runs/${runId}/rerun$`));
  await button(failed, "Rerun context").click();
  const response = await reran;
  expect(response.status()).toBe(202);
  expect(response.request().postDataJSON()).toEqual({ node_key: "context" });
  const next = stepRow(page, "context", 1);
  await expect(next).toContainText("ready");
  await expect(page.locator(".poc-run").getByText("latest run: running")).toBeVisible();
  await expect(button(page, "Rerun context")).toHaveCount(0);

  await advance(runId, "context", "succeeded");
  await expect(next).toContainText("succeeded");
});

test("observer_run_actions_are_disabled", async ({ page }) => {
  await setIdentity("observer-sub");
  await openPoc(page);
  await button(page, "T-2 Blocked seed task").click();
  const rerun = button(page, "Rerun developer");
  const cancel = button(page, "Cancel run");
  await expect(rerun).toHaveAttribute("aria-disabled", "true");
  await expect(cancel).toHaveAttribute("aria-disabled", "true");

  const writes = [];
  page.on("request", (request) => {
    if (request.method() === "POST" && request.url().includes("/runs/")) writes.push(request.url());
  });
  for (const control of [rerun, cancel]) {
    await control.click({ force: true });
    await control.press("Enter");
  }
  // The blocked run is still polled: a POST caused by a press would precede the next read.
  await page.waitForResponse((r) => new URL(r.url()).pathname.endsWith(`/runs/${seed.run_blocked}`));
  expect(writes).toEqual([]);
  await expect(page.locator(".poc-run").getByText("latest run: blocked")).toBeVisible();
});
