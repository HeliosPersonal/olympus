import { test, expect } from "@playwright/test";

// Decision inbox in the portal (owner-channel T1, AC-01), project `rust`.
const CONTROL = "http://127.0.0.1:4181";
const INBOX_API = /\/api\/v1\/inbox(\?.*)?$/;
const INBOX_LOGIN = "/api/v1/auth/login?return_to=%2F%23inbox";
// The approval node only starts waiting when it is reported `succeeded`.
const TO_APPROVAL = [
  ["context", "succeeded"],
  ["analysis", "succeeded"],
  ["developer", "succeeded"],
  ["qa", "succeeded"],
  ["join_dev_qa", "succeeded"],
  ["oracle_review", "succeeded"],
  ["oracle_gate", "gate_passed"],
  ["ci", "succeeded"],
  ["approval", "succeeded"],
];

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

// A fresh sign-in, then the hash route `hash` once `ready` is visible. Do not reuse the run-graph
// helper: it waits for `#poc/` after the core sign-in.
async function signedIn(page, hash, ready) {
  await page.goto("/");
  const landing = page.getByRole("button", { name: "Sign in", exact: true });
  await expect(landing.or(page.locator("aside"))).toBeVisible();
  if (await landing.isVisible()) await landing.click();
  await expect(page.locator("aside")).toBeVisible();
  await page.evaluate((h) => {
    window.location.hash = h;
  }, hash);
  const signIn = page.getByRole("link", { name: "Sign in", exact: true });
  await expect(signIn.or(ready)).toBeVisible();
  if (await signIn.isVisible()) {
    const inbox = hash.startsWith("#inbox");
    await signIn.click();
    await page.waitForURL(inbox ? /#inbox/ : /#poc/);
    const demo = page.getByRole("button", { name: "Sign in", exact: true });
    if (await demo.isVisible().catch(() => false)) await demo.click();
    await page.evaluate((h) => {
      window.location.hash = h;
    }, hash);
  }
  await expect(ready).toBeVisible();
}

const openPoc = (page) =>
  signedIn(
    page,
    `#poc/${seed.project_main}`,
    page.getByRole("button", { name: "Start run", exact: true }),
  );

const table = (page) => page.getByRole("table");

async function startRun(page) {
  const created = page.waitForResponse(
    (r) => /\/projects\/[^/]+\/runs$/.test(new URL(r.url()).pathname) && r.request().method() === "POST",
  );
  await page.getByRole("button", { name: "Start run" }).click();
  const response = await created;
  expect(response.status()).toBe(201);
  await expect(table(page).locator("tbody tr")).toHaveCount(10);
  return (await response.json()).run.id;
}

async function advance(runId, node, result) {
  await control("/advance", "POST", { run_id: runId, node_key: node, result });
}

// Starts T-1 and drives it until the production approval waits for the owner.
async function waitingRun(page) {
  await openPoc(page);
  const runId = await startRun(page);
  for (const [node, result] of TO_APPROVAL) await advance(runId, node, result);
  return runId;
}

const inbox = (page) => page.getByRole("table", { name: "Decision inbox" });
const rows = (page) => inbox(page).locator("tbody tr");
const rowWith = (page, text) => rows(page).filter({ hasText: text });
const blockedRow = (page) => page.locator(`tr[data-item-id="run:${seed.run_blocked}"]`);
const kindFilter = (page) => page.getByRole("combobox", { name: "Kind filter", exact: true });
const heading = (page) => page.getByRole("heading", { name: "Inbox item", exact: true });

test("inbox lists a blocked run and a waiting decision", async ({ page }) => {
  const runId = await waitingRun(page);
  await signedIn(page, "#inbox", inbox(page));
  await expect(rows(page)).toHaveCount(2);

  const blocked = rowWith(page, "Blocked run");
  await expect(blocked).toContainText("rework_limit_reached");
  await expect(blocked.getByText("Rerun step", { exact: true })).toBeVisible();

  const approval = rowWith(page, "Production approval");
  await expect(approval.getByText("Approve in portal", { exact: true })).toBeVisible();
  await expect(approval.getByRole("link", { name: "Open approval page", exact: true })).toHaveAttribute(
    "href",
    `#approval/${seed.project_main}/${runId}/approval`,
  );
});

test("kind filter narrows the table", async ({ page }) => {
  await waitingRun(page);
  await signedIn(page, "#inbox", inbox(page));
  await expect(rows(page)).toHaveCount(2);

  const narrowed = page.waitForRequest(
    (r) => INBOX_API.test(r.url()) && new URL(r.url()).searchParams.get("kind") === "production_approval",
    { timeout: 10000 },
  );
  await kindFilter(page).selectOption({ label: "Production approval" });
  await narrowed;
  await expect(rows(page)).toHaveCount(1);
  await expect(rowWith(page, "Production approval")).toHaveCount(1);

  const widened = page.waitForRequest(
    (r) => INBOX_API.test(r.url()) && !new URL(r.url()).searchParams.has("kind"),
    { timeout: 10000 },
  );
  await kindFilter(page).selectOption({ label: "All" });
  await widened;
  await expect(rows(page)).toHaveCount(2);
});

test("deep link opens the item", async ({ page }) => {
  await waitingRun(page);
  await signedIn(page, "#inbox", inbox(page));
  await blockedRow(page).getByRole("link", { name: "Open", exact: true }).click();

  const target = `#inbox/run:${seed.run_blocked}`;
  await expect.poll(() => decodeURIComponent(new URL(page.url()).hash)).toBe(target);
  await expect(heading(page)).toBeVisible();

  await page.reload();
  await expect(heading(page)).toBeVisible();
  await expect.poll(() => decodeURIComponent(new URL(page.url()).hash)).toBe(target);
});

test("missing item shows not found", async ({ page }) => {
  await signedIn(page, "#inbox", inbox(page));
  await page.evaluate((h) => {
    window.location.hash = h;
  }, "#inbox/run:00000000-0000-0000-0000-000000000000");
  await expect(page.getByRole("alert")).toHaveText("Inbox item not found");
});

test("malformed item hash shows not found without a page error", async ({ page }) => {
  const pageErrors = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));
  await signedIn(page, "#inbox", inbox(page));
  await page.evaluate((h) => {
    window.location.hash = h;
  }, "#inbox/%");
  await expect(page.getByRole("alert")).toHaveText("Inbox item not found");
  expect(pageErrors).toEqual([]);
});

test("observer sees hidden reason", async ({ page }) => {
  await setIdentity("observer-sub");
  await signedIn(page, "#inbox", inbox(page));
  await expect(blockedRow(page)).toContainText("Hidden");
  await expect(blockedRow(page)).not.toContainText("rework_limit_reached");
  await expect(page.getByText("Cancel run", { exact: true })).toHaveCount(0);
});

test("empty inbox", async ({ page }) => {
  await signedIn(page, "#inbox", inbox(page));
  await kindFilter(page).selectOption({ label: "Quota parked" });
  await expect(page.getByText("No pending decisions", { exact: true })).toBeVisible();
});

test("loading and error states with retry", async ({ page }) => {
  await signedIn(page, "#inbox", inbox(page));
  const held = [];
  await page.route(INBOX_API, (route) => {
    held.push(route);
  });
  await page.reload();
  await expect(page.getByText("Loading inbox", { exact: true })).toBeVisible();
  await expect.poll(() => held.length).toBeGreaterThan(0);

  await held[0].fulfill({
    status: 500,
    contentType: "application/json",
    body: JSON.stringify({ error: { code: "internal_error", message: "x" } }),
  });
  await expect(page.getByRole("alert")).toHaveText("Olympus core error");

  await page.unrouteAll({ behavior: "wait" });
  // Retry must reload at once: the automatic retry after a failed read comes four seconds later.
  const retried = page.waitForRequest(INBOX_API, { timeout: 2000 });
  await page.getByRole("button", { name: "Retry", exact: true }).click();
  await retried;
  await expect(inbox(page)).toBeVisible();
});

test("refused access states", async ({ page }) => {
  await signedIn(page, "#inbox", inbox(page));

  await page.route(INBOX_API, (route) =>
    route.fulfill({
      status: 403,
      contentType: "application/json",
      body: JSON.stringify({ error: { code: "forbidden", message: "forbidden" } }),
    }),
  );
  await page.reload();
  await expect(page.getByRole("alert")).toHaveText("Access denied");

  await page.unrouteAll({ behavior: "wait" });
  await page.route(INBOX_API, (route) =>
    route.fulfill({
      status: 401,
      contentType: "application/json",
      body: JSON.stringify({ error: { code: "unauthenticated", message: "unauthenticated" } }),
    }),
  );
  await page.reload();
  await expect(page.getByText("Sign in to Olympus core", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Sign in", exact: true })).toHaveAttribute("href", INBOX_LOGIN);
});

test("narrow screen and keyboard", async ({ page }) => {
  await signedIn(page, "#inbox", inbox(page));
  // The shell hides its sidebar at 800 px and below, so the phone width is set after sign-in.
  await page.setViewportSize({ width: 390, height: 844 });

  const fitsWidth = await page.evaluate(
    () => document.documentElement.scrollWidth <= document.documentElement.clientWidth,
  );
  expect(fitsWidth).toBe(true);

  await kindFilter(page).focus();
  const open = page.getByRole("link", { name: "Open", exact: true }).first();
  for (let press = 0; press < 10; press += 1) {
    if (await open.evaluate((el) => el === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  await expect(open).toBeFocused();
  expect(await open.evaluate((el) => getComputedStyle(el).outlineStyle)).not.toBe("none");

  await page.keyboard.press("Enter");
  await expect(heading(page)).toBeVisible();
});

// Records the owner's approval through the API with the browser session, as the approval page does.
async function decideApproval(page, runId) {
  const session = await page.request.get("/api/v1/auth/session");
  expect(session.ok(), "session read").toBe(true);
  const { csrf_token: csrf } = await session.json();
  const response = await page.request.post(
    `/api/v1/projects/${seed.project_main}/runs/${runId}/steps/approval/decision`,
    {
      headers: { "x-csrf-token": csrf, origin: new URL(page.url()).origin },
      data: { decision: "approved", subject: {} },
      timeout: 15000,
    },
  );
  expect(response.ok(), `decision -> ${response.status()}`).toBe(true);
}

test("a failed read keeps the rows and the next poll restores them", async ({ page }) => {
  await waitingRun(page);
  await signedIn(page, "#inbox", inbox(page));
  await expect(rows(page)).toHaveCount(2);

  let failures = 0;
  let served = 0;
  await page.route(INBOX_API, (route) => {
    if (failures === 0) {
      failures += 1;
      return route.fulfill({
        status: 500,
        contentType: "application/json",
        body: JSON.stringify({ error: { code: "internal_error", message: "x" } }),
      });
    }
    served += 1;
    return route.continue();
  });
  await expect.poll(() => failures, { timeout: 30000 }).toBe(1);
  // Right after the failed read the rows stay, and the screen says that it is reconnecting.
  await expect(page.getByText("Reconnecting to Olympus core…", { exact: true })).toBeVisible();
  await expect(rows(page)).toHaveCount(2);
  await expect.poll(() => served, { timeout: 30000 }).toBeGreaterThan(0);
  await expect(rows(page)).toHaveCount(2);
  await page.unrouteAll({ behavior: "wait" });
});

test("a resolved item disappears without a reload", async ({ page }) => {
  const runId = await waitingRun(page);
  await signedIn(page, "#inbox", inbox(page));
  await expect(rows(page)).toHaveCount(2);

  let loads = 0;
  page.on("load", () => {
    loads += 1;
  });
  await decideApproval(page, runId);
  await expect(rowWith(page, "Production approval")).toHaveCount(0, { timeout: 30000 });
  await expect(rows(page)).toHaveCount(1);
  expect(loads).toBe(0);
});
