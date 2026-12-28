import { test, expect } from "@playwright/test";

const CONTROL = "http://127.0.0.1:4181";
const ORIGIN = "http://127.0.0.1:4173";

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

// A route handler can still be answering a polled request when the test body ends. Wait for it
// while the page is open, so its errors are reported against the test that routed it.
test.afterEach(({ page }) => page.unrouteAll({ behavior: "wait" }));

async function openPoc(page, hash = `#poc/${seed.project_main}`) {
  await page.goto("/");
  const demo = page.getByRole("button", { name: "Sign in", exact: true });
  // Wait for either the demo sign-in or the signed-in shell, so the guard does not race the render.
  await expect(demo.or(page.locator("aside"))).toBeVisible();
  if (await demo.isVisible()) await demo.click();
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
    copy.querySelectorAll("select, button, label, details").forEach((el) => el.remove());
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
  expect(request.postDataJSON().source_revision).toBe(seed.source_revision);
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

const alertWith = (page, text) => page.locator(".poc-run").getByRole("alert").filter({ hasText: text });

// The server applies the action; the screen is told it was refused, or hears nothing.
const answers = [
  [
    "refused",
    (route) =>
      route.fulfill({
        status: 409,
        contentType: "application/json",
        body: JSON.stringify({ error: { code: "conflict", message: "refused by the test" } }),
      }),
    "refused by the test",
  ],
  ["lost", (route) => route.abort("connectionreset"), "Olympus core error"],
];

async function intercept(page, path, answer) {
  await page.route(path, async (route) => {
    expect((await route.fetch()).status()).toBe(202);
    await answer(route);
  });
}

for (const [name, answer, message] of answers) {
  test(`${name}_rerun_reloads_a_failed_run`, async ({ page }) => {
    await openPoc(page);
    const runId = await startRun(page);
    await advance(runId, "context", "failed");
    const rerun = button(stepRow(page, "context", 0), "Rerun context");
    await expect(rerun).toBeVisible();
    await expect(item(page, "T-1")).toContainText("Blocked");
    await intercept(page, `**/runs/${runId}/rerun`, answer);

    await rerun.click();
    await expect(alertWith(page, message)).toBeVisible();
    await expect(stepRow(page, "context", 1)).toContainText("ready");
    await expect(page.locator(".poc-run").getByText("latest run: running")).toBeVisible();
    await expect(item(page, "T-1")).toContainText("Running");
  });

  test(`${name}_cancel_reloads_at_once`, async ({ page }) => {
    await page.clock.install();
    await openPoc(page);
    const runId = await startRun(page);
    const cancel = button(page, "Cancel run");
    await expect(cancel).toBeVisible();
    await expect(item(page, "T-1")).toContainText("Running");
    // Stop the page's timers, so polling cannot be what brings the screen up to date.
    const polled = ["", "/attempts", "/artifacts"].map((tail) =>
      page.waitForResponse((r) => new URL(r.url()).pathname.endsWith(`/runs/${runId}${tail}`)),
    );
    await page.clock.pauseAt((await page.evaluate(() => Date.now())) + 2500);
    await Promise.all(polled);
    await intercept(page, `**/runs/${runId}/cancel`, answer);

    await cancel.click();
    await expect(alertWith(page, message)).toBeVisible();
    await expect(page.locator(".poc-run").getByText("latest run: cancelled")).toBeVisible();
    await expect(cancel).toHaveCount(0);
    await expect(item(page, "T-1")).toContainText("Draft");
  });
}

test("cancel_task_from_backlog", async ({ page }) => {
  await openPoc(page);
  const row = item(page, "T-1");
  const cancelled = posted(page, new RegExp(`/tasks/${seed.task_main}/cancel$`));
  await button(row, "Cancel T-1").click();
  expect((await cancelled).status()).toBe(200);
  await expect(row).toContainText("Cancelled");
  await expect(row.getByRole("button")).toHaveCount(0);
});

test("cancelled_task_offers_no_rerun", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await advance(runId, "context", "failed");
  const failed = stepRow(page, "context", 0);
  await expect(button(failed, "Rerun context")).toBeVisible();
  await button(item(page, "T-1"), "Cancel T-1").click();
  await expect(item(page, "T-1")).toContainText("Cancelled");
  await expect(failed).toContainText("failed");
  await expect(button(page, "Rerun context")).toHaveCount(0);
});

test("focus_stays_on_row_control_after_priority_change", async ({ page }) => {
  await openPoc(page);
  const session = await (await page.request.get("/api/v1/auth/session")).json();
  const post = async (path, data) => {
    const response = await page.request.post(`/api/v1/projects/${seed.project_main}${path}`, {
      headers: { "X-CSRF-Token": session.csrf_token, Origin: ORIGIN },
      data,
    });
    expect(response.ok(), `${path} -> ${response.status()}`).toBe(true);
    return response.json();
  };
  const title = "Keep my focus";
  const created = posted(page, /\/tasks$/);
  await page.getByRole("textbox", { name: "Task sentence" }).fill(title);
  await button(page, "Create draft").click();
  const { task } = await (await created).json();
  await expect(item(page, "T-3")).toContainText(title);
  const brief = { schema_version: 1, expected_result: "Focus stays", acceptance_criteria: ["It does"], notes: "" };
  await post(`/tasks/${task.id}/edit`, { expected_revision: 1, title, brief });

  const row = item(page, "T-3");
  await row.getByRole("combobox").selectOption("1");
  const queue = button(row, "Queue T-3");
  await queue.focus();
  await queue.press("Enter");
  await expect.poll(() => rowText(row)).toMatch(/(?<![\d-])1(?!\d)/);
  await expect(items(page).first()).toContainText(title);
  await expect(queue).toBeFocused();
});

// Answers every task list with the real one padded to `size` entries.
async function padTaskList(page, size) {
  await page.route(
    (url) => /\/projects\/[^/]+\/tasks$/.test(url.pathname),
    async (route) => {
      if (route.request().method() !== "GET") return route.fallback();
      const response = await route.fetch();
      const { tasks } = await response.json();
      const template = tasks.find((task) => !task.latest_run);
      const padding = Array.from({ length: size - tasks.length }, (_, n) => ({
        ...template,
        id: `00000000-0000-7000-8000-${String(n).padStart(12, "0")}`,
        task_key: `T-${1000 + n}`,
      }));
      await route.fulfill({ response, json: { tasks: [...tasks, ...padding] } });
    },
  );
}

const CAP_NOTICE = /Showing the first 100 tasks/;

test("full_task_list_says_there_may_be_more", async ({ page }) => {
  await padTaskList(page, 100);
  await openPoc(page);
  await expect(items(page)).toHaveCount(100);
  await expect(page.locator(".poc-intake").getByText(CAP_NOTICE)).toBeVisible();
  // The run panel's task picker is cut at the same size and says so too.
  await expect(page.locator(".poc-run").getByText(CAP_NOTICE)).toHaveCount(2);
});

test("shorter_task_list_has_no_cap_notice", async ({ page }) => {
  await padTaskList(page, 99);
  await openPoc(page);
  await expect(items(page)).toHaveCount(99);
  await expect(page.getByText(CAP_NOTICE)).toHaveCount(0);
});

test("saved_but_not_reloaded_is_reported", async ({ page }) => {
  await openPoc(page);
  await expect(items(page)).toHaveCount(2);
  const lists = (url) => /\/projects\/[^/]+\/tasks$/.test(url.pathname);
  const offline = (route) => (route.request().method() === "GET" ? route.abort("connectionreset") : route.fallback());
  await page.route(lists, offline);

  const created = posted(page, /\/tasks$/);
  await page.getByRole("textbox", { name: "Task sentence" }).fill("Saved while offline");
  await button(page, "Create draft").click();
  expect((await created).status()).toBe(201);
  const notice = alertWith(page, "Saved, but the list could not be reloaded");
  await expect(notice).toBeVisible();

  await page.unroute(lists, offline);
  await page.getByRole("combobox", { name: "State filter" }).selectOption({ label: "Draft" });
  await expect(item(page, "T-3")).toContainText("Saved while offline");
  await expect(notice).toHaveCount(0);
});

test("started_task_with_cancelled_run_offers_no_queue", async ({ page }) => {
  await openPoc(page);
  const title = "Started then cancelled";
  const created = posted(page, /\/tasks$/);
  await page.getByRole("textbox", { name: "Task sentence" }).fill(title);
  await button(page, "Create draft").click();
  const { task } = await (await created).json();
  const row = item(page, "T-3");
  await expect(row).toContainText(title);

  const session = await (await page.request.get("/api/v1/auth/session")).json();
  const brief = { schema_version: 1, expected_result: "It runs", acceptance_criteria: ["It does"], notes: "" };
  const edited = await page.request.post(`/api/v1/projects/${seed.project_main}/tasks/${task.id}/edit`, {
    headers: { "X-CSRF-Token": session.csrf_token, Origin: ORIGIN },
    data: { expected_revision: 1, title, brief },
  });
  expect(edited.status()).toBe(200);

  const queued = posted(page, /\/tasks\/[^/]+\/queue$/);
  await button(row, "Queue T-3").click();
  expect((await queued).status()).toBe(200);
  await button(row, "Start T-3").click();
  await expect(row).toContainText("Running");
  await button(page, "Cancel run").click();
  await expect(page.locator(".poc-run").getByText("latest run: cancelled")).toBeVisible();

  await expect(row).toContainText("Backlog");
  await expect(button(row, "Start T-3")).toBeVisible();
  await expect(button(row, "Queue T-3")).toHaveCount(0);
});

test("brief_editor_makes_a_new_task_queueable", async ({ page }) => {
  await openPoc(page);
  await page.getByRole("textbox", { name: "Task sentence" }).fill("Greet by name");
  await button(page, "Create draft").click();
  await page.setViewportSize({ width: 390, height: 900 });
  const row = item(page, "T-3");
  await row.locator("summary").click();
  const result = row.getByLabel("Expected result T-3");
  const criteria = row.getByLabel("Acceptance criteria T-3");
  await expect(row.getByText("Expected result", { exact: true })).toBeVisible();
  await expect(row.getByText("Acceptance criteria, one per line", { exact: true })).toBeVisible();
  const resultBox = await result.boundingBox();
  const criteriaBox = await criteria.boundingBox();
  expect(resultBox.x).toBeCloseTo(criteriaBox.x);
  expect(resultBox.width).toBeCloseTo(criteriaBox.width);
  expect(criteriaBox.y).toBeGreaterThan(resultBox.y + resultBox.height);
  await result.fill("The greeter greets the operator");
  await criteria.fill("The greeting names the operator\n\nIt is polite");
  const edited = posted(page, /\/tasks\/[^/]+\/edit$/);
  await button(row, "Save brief T-3").click();
  const response = await edited;
  expect(response.status()).toBe(200);
  expect(response.request().postDataJSON().brief.acceptance_criteria).toEqual([
    "The greeting names the operator",
    "It is polite",
  ]);
  await button(row, "Queue T-3").click();
  await expect(button(row, "Start T-3")).toBeVisible();
});

// Free-text intake (portfolio-expansion T20). Assumed UI, to be matched by the implementation:
// - a radiogroup "Intake mode" with radios "Form" and "Free text";
// - a textbox "Task description" in free-text mode, submitted by the button "Create draft";
// - the intake region "Intake T-3" holding the source text, status, threads, changes and proposal;
// - a thread textbox "Reply to the analyst" and the button "Reply";
// - a link "Open question for T-3" whose href is #poc/<project>/task/<task>/thread/<thread>;
// - the region "Proposed change" with the buttons "Apply" and "Dismiss";
// - the button "Retry" on a failed analysis.
// The analyst is the deterministic fixture: "[complete]" gives a full brief, "[fail-once]" fails
// the first analysis, and a question is asked unless the owner reply names a scope.
const intakeRegion = (page) => page.getByRole("region", { name: "Intake T-3" });
const modeRadio = (page, name) => page.getByRole("radiogroup", { name: "Intake mode" }).getByRole("radio", { name, exact: true });
const threadHash = (project, task, thread) =>
  thread ? `#poc/${project}/task/${task}/thread/${thread}` : `#poc/${project}/task/${task}`;
const replyPosted = (page) => posted(page, /\/intake\/threads\/[^/]+\/replies$/);
const SMILE = String.fromCodePoint(0x1f600);

async function submitFreeText(page, text) {
  await modeRadio(page, "Free text").click();
  await page.getByRole("textbox", { name: "Task description" }).fill(text);
  const created = posted(page, /\/tasks\/free-text$/);
  await button(page, "Create draft").click();
  const response = await created;
  expect(response.status()).toBe(201);
  return response.json();
}

// The 201 answer of a submission carries no threads yet; the thread exists once the analyst asks.
// Null when the task has no thread (a complete brief asks nothing).
async function intakeThreadId(page, task) {
  const response = await page.request.get(`/api/v1/projects/${seed.project_main}/tasks/${task.id}/intake`);
  expect(response.status()).toBe(200);
  const { threads } = await response.json();
  return threads[0]?.id ?? null;
}

test("free text creates and refines the same task through a thread", async ({ page }) => {
  await openPoc(page);
  const runPosts = [];
  page.on("request", (request) => {
    if (request.method() === "POST" && /\/runs(\/|$)/.test(new URL(request.url()).pathname)) runPosts.push(request.url());
  });
  const { task } = await submitFreeText(page, "Monthly export of the orders");
  const question = "Should the export use the current filters or all data?";
  await expect(intakeRegion(page).getByText(question, { exact: true })).toBeVisible();
  const threadId = await intakeThreadId(page, task);
  expect(threadId).not.toBeNull();

  const link = page.getByRole("link", { name: "Open question for T-3", exact: true });
  await expect(link).toHaveAttribute("href", new RegExp(`${threadHash(seed.project_main, task.id, threadId)}$`));

  // A fresh page load, from the notification's link.
  await openPoc(page, threadHash(seed.project_main, task.id, threadId));
  await expect(intakeRegion(page).getByText(question, { exact: true })).toBeVisible();
  await expect(items(page)).toHaveCount(3);

  const replied = replyPosted(page);
  await intakeRegion(page).getByRole("textbox", { name: "Reply to the analyst" }).fill("all");
  await intakeRegion(page).getByRole("button", { name: "Reply", exact: true }).click();
  expect((await replied).status()).toBe(202);

  const region = intakeRegion(page);
  await expect(region.getByText("The export contains all data.", { exact: true })).toBeVisible();
  await expect(region.getByText("The downloaded file opens as CSV.", { exact: true })).toBeVisible();
  await expect(region).toContainText("The owner downloads a report with all data.");
  await expect(region).toContainText("Revision 2");
  await expect(region).toContainText("Brief ready");
  await expect(items(page)).toHaveCount(3);

  // The draft is refined but not launched: queueing and starting stay explicit.
  const row = item(page, "T-3");
  await expect(row).toContainText("Monthly export of the orders");
  await expect(button(row, "Queue T-3")).toBeVisible();
  await expect(button(row, "Start T-3")).toHaveCount(0);
  await expect(row).not.toContainText("Running");
  expect(runPosts).toEqual([]);
});

test("free text shows conflict and preserves the owner edit", async ({ page }) => {
  await openPoc(page);
  // The first analysis fails, so the owner can edit the draft before the retry. The retry reuses
  // the captured input, whose expected result was empty, so the proposal conflicts with the edit.
  const text = "Monthly export [complete] [fail-once]";
  const { task } = await submitFreeText(page, text);
  const region = intakeRegion(page);
  await expect(region).toContainText("Analysis failed");

  const session = await (await page.request.get("/api/v1/auth/session")).json();
  const edited = await page.request.post(`/api/v1/projects/${seed.project_main}/tasks/${task.id}/edit`, {
    headers: { "X-CSRF-Token": session.csrf_token, Origin: ORIGIN },
    data: {
      expected_revision: 1,
      title: text,
      brief: { schema_version: 1, expected_result: "My own expected result", acceptance_criteria: [], notes: "" },
    },
  });
  expect(edited.status()).toBe(200);

  const retried = posted(page, /\/intake\/jobs\/[^/]+\/retry$/);
  await button(region, "Retry").click();
  expect((await retried).status()).toBe(202);

  const proposal = region.getByRole("region", { name: "Proposed change" });
  await expect(proposal).toContainText("The owner downloads a report with all data.");
  await expect(region.getByText("My own expected result", { exact: true })).toBeVisible();

  // The conflict stays visible after a fresh load until the owner acts.
  const thread = await intakeThreadId(page, task);
  await openPoc(page, threadHash(seed.project_main, task.id, thread));
  await expect(intakeRegion(page).getByRole("region", { name: "Proposed change" })).toBeVisible();
  await expect(intakeRegion(page).getByText("My own expected result", { exact: true })).toBeVisible();

  const resolved = posted(page, /\/intake\/proposals\/[^/]+\/resolve$/);
  await intakeRegion(page).getByRole("region", { name: "Proposed change" }).getByRole("button", { name: "Dismiss", exact: true }).click();
  expect((await resolved).request().postDataJSON().action).toBe("dismiss");
  await expect(intakeRegion(page).getByRole("region", { name: "Proposed change" })).toHaveCount(0);
  await expect(intakeRegion(page).getByRole("button", { name: "Apply", exact: true })).toHaveCount(0);
  await expect(intakeRegion(page).getByText("My own expected result", { exact: true })).toBeVisible();
});

test("free text preserves input through a recoverable failure", async ({ page }) => {
  await openPoc(page);
  const text = "Monthly export [fail-once]";
  const { task } = await submitFreeText(page, text);
  const region = intakeRegion(page);
  await expect(region).toContainText("Analysis failed");
  await expect(region).toContainText(text);

  const retried = posted(page, /\/intake\/jobs\/[^/]+\/retry$/);
  await button(region, "Retry").click();
  expect((await retried).status()).toBe(202);
  await expect(region.getByText("Should the export use the current filters or all data?", { exact: true })).toBeVisible();

  // A busy thread refuses the reply; the typed reply stays in the box.
  const reply = region.getByRole("textbox", { name: "Reply to the analyst" });
  await reply.fill("all");
  const busy = "**/intake/threads/*/replies";
  await page.route(busy, (route) =>
    route.fulfill({
      status: 409,
      contentType: "application/json",
      body: JSON.stringify({ error: { code: "thread_busy", message: "thread busy" } }),
    }),
  );
  await region.getByRole("button", { name: "Reply", exact: true }).click();
  await expect(region.getByRole("alert").filter({ hasText: /busy/i })).toBeVisible();
  await expect(reply).toHaveValue("all");
  await page.unroute(busy);

  const replied = replyPosted(page);
  await region.getByRole("button", { name: "Reply", exact: true }).click();
  expect((await replied).status()).toBe(202);
  await expect(region.getByText("The export contains all data.", { exact: true })).toBeVisible();

  // An observer of the same project cannot start or answer intake; the mode is disabled for them.
  const thread = await intakeThreadId(page, task);
  await setIdentity("observer-sub");
  await page.context().clearCookies();
  await openPoc(page, threadHash(seed.project_main, task.id, thread));
  await expect(modeRadio(page, "Free text")).toHaveAttribute("aria-disabled", "true");
  await expect(page.getByRole("textbox", { name: "Task description" })).toHaveCount(0);
});

test("switching modes preserves each unsent input", async ({ page }) => {
  await openPoc(page);
  const form = modeRadio(page, "Form");
  const free = modeRadio(page, "Free text");
  const sentence = page.getByRole("textbox", { name: "Task sentence" });
  const description = page.getByRole("textbox", { name: "Task description" });

  await expect(sentence).toBeVisible();
  await sentence.fill("Form text kept");
  await free.focus();
  await page.keyboard.press("Space");
  await expect(description).toBeVisible();
  await description.fill("Free text kept");

  // Two keyboard toggles: Free text, then Form. Each mode shows its own unsent input.
  await form.focus();
  await page.keyboard.press("Space");
  await expect(sentence).toHaveValue("Form text kept");
  await free.focus();
  await page.keyboard.press("Space");
  await expect(description).toHaveValue("Free text kept");

  // Length counts Unicode scalar values: 8,000 emoji (16,000 UTF-16 units) pass, 8,001 are refused.
  const create = button(page, "Create draft");
  await description.fill(SMILE.repeat(8000));
  await expect(create).toBeEnabled();
  await description.fill(SMILE.repeat(8001));
  await expect(create).toBeDisabled();
  await expect(description).toHaveAttribute("aria-invalid", "true");
});
