import { test, expect } from "@playwright/test";

const CONTROL = "http://127.0.0.1:4181";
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

async function setIdentity(subject) {
  await control("/identity", "POST", { subject });
}

test.beforeEach(async ({ page }) => {
  seed = await control("/reset", "POST");
  await setIdentity("owner-sub");
  await page.addInitScript(() => localStorage.setItem("gf.locale", "en"));
  await page.route("**/api/v1/projects/*/source-revision", (route) =>
    route.fulfill({ json: { source_revision: FIXTURE_SOURCE_REVISION } }),
  );
});

const nav = (page) => page.locator("aside");

async function demoSignIn(page) {
  const button = page.getByRole("button", { name: "Sign in", exact: true });
  await button.click();
  await expect(nav(page)).toBeVisible();
}

async function openPoc(page, hash = "#poc") {
  await page.goto("/");
  await demoSignIn(page);
  await page.evaluate((h) => {
    window.location.hash = h;
  }, hash);
  const signIn = page.getByRole("link", { name: "Sign in", exact: true });
  await expect(
    signIn.or(page.getByRole("button", { name: "Start run" })).or(page.getByRole("alert")).or(page.getByText("No tasks in this project")),
  ).toBeVisible();
  if (await signIn.isVisible()) {
    await signIn.click();
    await page.waitForURL(/#poc/);
    const demo = page.getByRole("button", { name: "Sign in", exact: true });
    if (await demo.isVisible().catch(() => false)) await demo.click();
    await page.evaluate((h) => {
      window.location.hash = h;
    }, hash);
  }
}

async function remount(page) {
  await nav(page).getByRole("link", { name: "Projects", exact: true }).click();
  await nav(page).getByRole("link", { name: "Rust run" }).click();
}

async function selectTask(page, key) {
  const clickable = page
    .locator("button, a, [role=tab], [role=option]")
    .filter({ hasText: new RegExp(`\\b${key}\\b`) });
  if ((await clickable.count()) > 0) await clickable.first().click();
  await expect(page.locator(".poc-run").getByText(key).first()).toBeVisible();
}

const table = (page) => page.getByRole("table");
const stepRow = (page, node) =>
  table(page)
    .getByRole("row")
    .filter({ has: page.getByRole("cell", { name: node, exact: true }) });

async function startRun(page) {
  const created = page.waitForResponse(
    (r) => /\/api\/v1\/projects\/[^/]+\/runs$/.test(r.url()) && r.request().method() === "POST",
  );
  await page.getByRole("button", { name: "Start run" }).click();
  const response = await created;
  expect(response.status()).toBe(201);
  expect(response.request().postDataJSON().source_revision).toBe(FIXTURE_SOURCE_REVISION);
  const body = await response.json();
  await expect(table(page).locator("tbody tr")).toHaveCount(10);
  return body.run.id;
}

const runBody = (taskId) => ({
  task_id: taskId,
  expected_task_revision: 1,
  workflow_key: "default",
  source_revision: FIXTURE_SOURCE_REVISION,
  role_policy: { schema_version: 1, roles: {} },
  budget: { schema_version: 1, max_wall_clock_ms: 7200000, max_attempts_per_step: 3, max_cost_usd_micros: null },
  route: { schema_version: 1, kind: "production_only", targets: ["production"] },
});

test("screen_keeps_dark_theme", async ({ page }) => {
  await openPoc(page);
  await expect(page.getByRole("button", { name: "Start run" })).toBeVisible();
  const result = await page.evaluate(() => {
    const parse = (c) => c.match(/[\d.]+/g).map(Number);
    const lum = ([r, g, b]) => {
      const f = (v) => {
        v /= 255;
        return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const poc = document.querySelector(".poc-run");
    let bg = poc;
    let bgColor = "rgba(0, 0, 0, 0)";
    while (bg) {
      bgColor = getComputedStyle(bg).backgroundColor;
      if (parseFloat(parse(bgColor)[3] ?? 1) !== 0) break;
      bg = bg.parentElement;
    }
    const fg = lum(parse(getComputedStyle(poc).color));
    const back = lum(parse(bgColor));
    const ratio = (Math.max(fg, back) + 0.05) / (Math.min(fg, back) + 0.05);
    return {
      scheme: getComputedStyle(document.documentElement).colorScheme,
      body: getComputedStyle(document.body).backgroundColor,
      shell: document.querySelector(".shell") ? getComputedStyle(document.querySelector(".shell")).backgroundColor : null,
      ratio,
    };
  });
  expect(result.scheme).toBe("dark");
  expect([result.body, result.shell]).toContain("rgb(16, 17, 23)");
  expect(result.ratio).toBeGreaterThanOrEqual(4.5);
});

test("progress_changes_only_after_api_change", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  const before = await table(page).innerText();
  await page.waitForTimeout(5000);
  expect(await table(page).innerText()).toBe(before);
  await control("/advance", "POST", { run_id: runId, node_key: "context", result: "succeeded" });
  await expect(stepRow(page, "context")).toContainText("succeeded", { timeout: 5000 });
  await expect(stepRow(page, "analysis")).toContainText("ready", { timeout: 5000 });
});

test("start_run_shows_steps_from_rust", async ({ page }) => {
  await openPoc(page);
  await startRun(page);
  const body = table(page).locator("tbody tr");
  await expect(body).toHaveCount(10);
  await expect(body.filter({ hasText: /\bready\b/ })).toHaveCount(1);
  await expect(stepRow(page, "context")).toContainText("ready");
  await expect(body.filter({ hasText: /\bpending\b/ })).toHaveCount(9);
  for (const heading of ["Node", "Kind", "Iteration", "Status", "Reason"]) {
    await expect(table(page).getByRole("columnheader", { name: heading, exact: true })).toBeVisible();
  }
});

test("blocked_run_shows_reason", async ({ page }) => {
  await openPoc(page, `#poc/${seed.project_main}`);
  await selectTask(page, "T-2");
  await expect(
    page.getByRole("alert").filter({ hasText: "Run blocked: rework_limit_reached" }),
  ).toBeVisible();
});

test("stale_task_revision_is_reported", async ({ page }) => {
  await openPoc(page);
  await expect(page.getByRole("button", { name: "Start run" })).toBeVisible();
  await control("/edit-task", "POST", { task_id: seed.task_main });
  await page.getByRole("button", { name: "Start run" }).click();
  await expect(
    page.getByRole("alert").filter({ hasText: "Task changed since it was loaded. Reload." }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "Reload" })).toBeVisible();
  const response = await page.request.get(
    `/api/v1/projects/${seed.project_main}/tasks/${seed.task_main}`,
  );
  expect(response.status()).toBe(200);
  expect((await response.json()).task.latest_run).toBeNull();
});

test("stale_label_after_10s_without_update", async ({ page }) => {
  await openPoc(page);
  await startRun(page);
  await control("/stop-api", "POST");
  await expect(page.getByText(/Stale ·/)).toBeVisible({ timeout: 12000 });
});

test("observer_cannot_open_other_project", async ({ page }) => {
  await setIdentity("observer-sub");
  await openPoc(page, `#poc/${seed.project_other}`);
  await expect(page.getByRole("alert").filter({ hasText: "Access denied" })).toBeVisible();
  const text = await page.locator("body").innerText();
  expect(text).not.toContain("SEED-SECRET-B");
  expect(text).not.toContain("secret.txt");
  const artifact = await page.request.get(
    `/api/v1/projects/${seed.project_other}/artifacts/${seed.project_other_artifact}`,
  );
  expect(artifact.status()).toBe(404);
});

test("empty_project_state", async ({ page }) => {
  await openPoc(page, `#poc/${seed.project_empty}`);
  await expect(page.getByText("No tasks in this project")).toBeVisible();
});

test("loading_state_is_announced", async ({ page }) => {
  await openPoc(page);
  await expect(page.getByRole("button", { name: "Start run" })).toBeVisible();
  await page.route("**/api/v1/**", async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 500));
    await route.continue();
  });
  await remount(page);
  await expect(page.locator('[role="status"][aria-busy="true"]')).toBeVisible();
  await expect(page.getByText("Loading from Olympus core")).toBeVisible();
});

test("error_state_has_retry", async ({ page }) => {
  await openPoc(page);
  await expect(page.getByRole("button", { name: "Start run" })).toBeVisible();
  await page.route("**/api/v1/projects", (route) =>
    route.fulfill({
      status: 500,
      contentType: "application/json",
      body: JSON.stringify({ error: { code: "internal", message: "internal" } }),
    }),
  );
  await remount(page);
  await expect(page.getByRole("alert").filter({ hasText: "Olympus core error" })).toBeVisible();
  await page.unroute("**/api/v1/projects");
  await page.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByRole("button", { name: "Start run" })).toBeVisible();
});

test("unauthenticated_state_links_to_login", async ({ page }) => {
  await page.goto("/");
  await demoSignIn(page);
  await nav(page).getByRole("link", { name: "Rust run" }).click();
  await expect(page.getByText("Sign in to Olympus core")).toBeVisible();
  const link = page.getByRole("link", { name: "Sign in", exact: true });
  await expect(link).toHaveAttribute("href", "/api/v1/auth/login?return_to=%2F%23poc");
});

test("keyboard_reaches_start_and_shows_focus_ring", async ({ page }) => {
  await openPoc(page);
  const start = page.getByRole("button", { name: "Start run" });
  await expect(start).toBeVisible();
  await page.locator("#poc-title").click();
  let focused = false;
  for (let i = 0; i < 40 && !focused; i++) {
    await page.keyboard.press("Tab");
    focused = await page.evaluate(
      () => document.activeElement?.textContent?.trim() === "Start run",
    );
  }
  expect(focused, "Start run must be reachable within 40 Tab presses").toBe(true);
  const outline = await start.evaluate((el) => {
    const s = getComputedStyle(el);
    return { style: s.outlineStyle, width: parseFloat(s.outlineWidth) };
  });
  expect(outline.style).not.toBe("none");
  expect(outline.width).toBeGreaterThanOrEqual(2);
  await page.keyboard.press("Enter");
  await expect(table(page).locator("tbody tr")).toHaveCount(10);
});

test("reduced_motion_has_no_running_animation", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openPoc(page);
  await startRun(page);
  const running = await page.evaluate(() => {
    const poc = document.querySelector(".poc-run");
    return document
      .getAnimations()
      .filter((a) => a.playState === "running" && poc.contains(a.effect.target)).length;
  });
  expect(running).toBe(0);
});

test("fits_viewport_desktop_and_mobile", async ({ page }) => {
  await openPoc(page);
  const start = page.getByRole("button", { name: "Start run" });
  await expect(start).toBeVisible();
  const fits = async () =>
    page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
  for (const size of [
    { width: 1440, height: 1000 },
    { width: 390, height: 844 },
  ]) {
    await page.setViewportSize(size);
    expect(await fits(), `ready state at ${size.width}`).toBe(true);
    await start.scrollIntoViewIfNeeded();
    const box = await start.boundingBox();
    expect(box).not.toBeNull();
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(size.width);
    const inside = await start.evaluate((el) => {
      const r = el.getBoundingClientRect();
      return r.top >= 0 && r.bottom <= window.innerHeight;
    });
    expect(inside, `Start run inside viewport at ${size.width}`).toBe(true);
  }
  await startRun(page);
  for (const size of [
    { width: 390, height: 844 },
    { width: 1440, height: 1000 },
  ]) {
    await page.setViewportSize(size);
    expect(await fits(), `run state at ${size.width}`).toBe(true);
  }
});

test("reconnects_after_api_restart", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await control("/stop-api", "POST");
  await expect(page.getByText("Reconnecting to Olympus core…")).toBeVisible({ timeout: 6000 });
  await expect(table(page).locator("tbody tr")).toHaveCount(10);
  await expect(stepRow(page, "context")).toContainText("ready");
  await control("/start-api", "POST");
  await expect(page.getByText("Reconnecting to Olympus core…")).toBeHidden({ timeout: 10000 });
  await control("/advance", "POST", { run_id: runId, node_key: "context", result: "succeeded" });
  await expect(stepRow(page, "context")).toContainText("succeeded", { timeout: 10000 });
});

test("observer_write_is_denied", async ({ page }) => {
  await setIdentity("observer-sub");
  await openPoc(page);
  const start = page.getByRole("button", { name: "Start run" });
  await expect(start).toHaveAttribute("aria-disabled", "true");
  await expect(page.getByText("Read-only access: observers cannot start runs")).toBeVisible();
  const session = await (await page.request.get("/api/v1/auth/session")).json();
  expect(session.state).toBe("member");
  const response = await page.request.post(`/api/v1/projects/${seed.project_main}/runs`, {
    headers: {
      "X-CSRF-Token": session.csrf_token,
      "Idempotency-Key": "observer-write-attempt",
      Origin: "http://127.0.0.1:4173",
    },
    data: runBody(seed.task_main),
  });
  expect(response.status()).toBe(403);
  expect((await response.json()).error.code).toBe("forbidden");
  const task = await page.request.get(
    `/api/v1/projects/${seed.project_main}/tasks/${seed.task_main}`,
  );
  expect((await task.json()).task.latest_run).toBeNull();
});
