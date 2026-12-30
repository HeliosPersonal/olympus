import { test, expect } from "@playwright/test";
import { stepName } from "./step-names.js";

// AC-15 live run graph in the portal, project `rust` (rust-core T15).
const CONTROL = "http://127.0.0.1:4181";
const GRAPH_URL = /\/api\/v1\/projects\/[^/]+\/runs\/[^/]+\/graph$/;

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

// A fresh sign-in, then the hash route `hash` once `ready` is visible.
async function signedIn(page, hash, ready) {
  await page.goto("/");
  // Wait for either the landing sign-in or the signed-in shell, and click only when the button is there.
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
    await signIn.click();
    await page.waitForURL(/#poc/);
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

// Navigates inside the signed-in app.
async function gotoGraph(page, project, run) {
  await page.evaluate((h) => {
    window.location.hash = h;
  }, `#poc/${project}/run/${run}`);
  await expect(graph(page)).toBeVisible();
  await expect(tree(page)).toBeVisible();
}

const graph = (page) => page.getByRole("region", { name: "Run graph" });
const tree = (page) => page.getByRole("tree", { name: "Workflow graph" });
const treeitem = (page, key) => tree(page).getByRole("treeitem", { name: new RegExp(`^${stepName(key)}, `) });
const detail = (page) => page.getByRole("complementary", { name: "Node detail" });
const backlog = (page) => page.getByRole("list", { name: "Task list" });
const items = (page) => backlog(page).getByRole("listitem");
const item = (page, key) => items(page).filter({ hasText: new RegExp(`${key}(?!\\d)`) });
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

// The node detail panel stays inside the page width and off the shell sidebar.
const detailPlacement = (page) =>
  page.evaluate(() => {
    const rect = (el) => el.getBoundingClientRect();
    const panel = rect(document.querySelector('aside[aria-label="Node detail"]'));
    const nav = document.querySelector(".shell > aside");
    const navShown = nav !== null && getComputedStyle(nav).display !== "none" && rect(nav).width > 0;
    const nb = navShown ? rect(nav) : null;
    const overlapsNav =
      nb !== null &&
      panel.left < nb.right &&
      nb.left < panel.right &&
      panel.top < nb.bottom &&
      nb.top < panel.bottom;
    return { withinWidth: panel.left >= 0 && panel.right <= window.innerWidth, overlapsNav };
  });

const SUCCEEDED_UP_TO_REVIEW = ["context", "analysis", "developer", "qa", "join_dev_qa", "oracle_review"];

test("node_states_render_as_text", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await advance(runId, "context", "succeeded");
  await gotoGraph(page, seed.project_main, runId);
  await expect(treeitem(page, "context")).toContainText("Succeeded");
  await expect(treeitem(page, "analysis")).toContainText("Ready");
});

test("active_node_is_marked", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await gotoGraph(page, seed.project_main, runId);
  await expect(tree(page).locator('[aria-current="step"]')).toHaveCount(1);
  await expect(treeitem(page, "context")).toHaveAttribute("aria-current", "step");
  await expect(treeitem(page, "context")).toContainText("Active");
});

test("parallel_running_nodes_are_marked", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await advance(runId, "context", "succeeded");
  await advance(runId, "analysis", "succeeded");
  // Rewrite the graph response so that developer and qa are both running and active.
  await page.route(GRAPH_URL, async (route) => {
    const headers = { ...route.request().headers() };
    delete headers["if-none-match"];
    const response = await route.fetch({ headers });
    const body = await response.json();
    for (const node of body.nodes) {
      node.is_active = node.node_key === "developer" || node.node_key === "qa";
      if (node.is_active) node.state = "running";
    }
    await route.fulfill({ response, json: body });
  });
  await gotoGraph(page, seed.project_main, runId);
  for (const key of ["developer", "qa"]) {
    await expect(treeitem(page, key)).toHaveAttribute("aria-current", "step");
    await expect(treeitem(page, key)).toContainText("Running");
    await expect(treeitem(page, key)).toContainText("Active");
  }
  await expect(tree(page).locator('[aria-current="step"]')).toHaveCount(2);
});

test("rework_loop_is_visible", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  for (const node of SUCCEEDED_UP_TO_REVIEW) await advance(runId, node, "succeeded");
  await advance(runId, "oracle_gate", "gate_failed");
  await gotoGraph(page, seed.project_main, runId);
  await expect(treeitem(page, "developer")).toContainText("iteration 2 of 4");
  await expect(tree(page).getByText("rework ≤ 3", { exact: true })).toBeVisible();
  await treeitem(page, "developer").focus();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toContainText("Attempts 1");
  await expect(detail(page)).toContainText("Rework 1/3");
});

test("join_shows_progress", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  for (const node of ["context", "analysis", "developer"]) await advance(runId, node, "succeeded");
  await gotoGraph(page, seed.project_main, runId);
  await expect(treeitem(page, "join_dev_qa")).toContainText("1 of 2");
  await advance(runId, "qa", "succeeded");
  await expect(treeitem(page, "join_dev_qa")).toContainText("2 of 2");
});

test("graph_updates_without_reload", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await gotoGraph(page, seed.project_main, runId);
  await expect(treeitem(page, "context")).toContainText("Ready");
  await page.evaluate(() => {
    window.__noReload = "kept";
  });
  await advance(runId, "context", "succeeded");
  await expect(treeitem(page, "context")).toContainText("Succeeded", { timeout: 5000 });
  await expect(graph(page).getByRole("status")).toContainText("Context is now Succeeded");
  expect(await page.evaluate(() => window.__noReload)).toBe("kept");
});

test("graph_denied_state", async ({ page }) => {
  await setIdentity("observer-sub");
  // The denial belongs to the graph screen itself, not to the poc page around it.
  await signedIn(
    page,
    `#poc/${seed.project_other}/run/${seed.run_other}`,
    graph(page).getByText("Access denied", { exact: true }),
  );
  await expect(graph(page).getByText("Access denied", { exact: true })).toBeVisible();
  await expect(graph(page).getByRole("treeitem")).toHaveCount(0);
});

test("reduced_motion_no_animation_same_state", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openPoc(page);
  const runId = await startRun(page);
  await gotoGraph(page, seed.project_main, runId);
  const animationsInGraph = () =>
    page.evaluate(() => {
      const tree = document.querySelector('[role="tree"]');
      return document
        .getAnimations()
        .filter((a) => a.effect?.target && tree.contains(a.effect.target)).length;
    });
  // Control: with motion allowed the active node pulses.
  await expect.poll(animationsInGraph).toBeGreaterThan(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(animationsInGraph).toBe(0);
  await expect(treeitem(page, "context")).toContainText("Active");
  await expect(treeitem(page, "context")).toContainText("Ready");
});

test("keyboard_navigation", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await gotoGraph(page, seed.project_main, runId);
  const tabStops = () => tree(page).locator('[tabindex="0"]');
  await expect(tabStops()).toHaveCount(1);

  await page.getByRole("link", { name: "Back to run", exact: true }).focus();
  await page.keyboard.press("Tab");
  await expect(treeitem(page, "context")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(treeitem(page, "analysis")).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(treeitem(page, "developer")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(treeitem(page, "qa")).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(treeitem(page, "developer")).toBeFocused();
  await page.keyboard.press("Home");
  await expect(treeitem(page, "context")).toBeFocused();
  await page.keyboard.press("End");
  await expect(treeitem(page, "deploy")).toBeFocused();

  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
  await expect(detail(page)).toContainText("Deploy");
  await expect(tabStops()).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(detail(page)).toBeHidden();
  await expect(treeitem(page, "deploy")).toBeFocused();

  await page.keyboard.press("Tab");
  const insideTree = await page.evaluate(() => Boolean(document.activeElement?.closest('[role="tree"]')));
  expect(insideTree).toBe(false);
});

test("graph_fits_viewports", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await gotoGraph(page, seed.project_main, runId);
  const pageFits = () =>
    page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

  await page.setViewportSize({ width: 1440, height: 1000 });
  expect(await pageFits()).toBe(true);

  await page.setViewportSize({ width: 390, height: 844 });
  expect(await pageFits()).toBe(true);
  const scrollsInside = await page.evaluate(() => {
    let box = document.querySelector('[role="tree"]').parentElement;
    while (box && getComputedStyle(box).overflowX !== "auto") box = box.parentElement;
    return box !== null && box.scrollWidth > box.clientWidth;
  });
  expect(scrollsInside).toBe(true);
  const context = await treeitem(page, "context").boundingBox();
  const deploy = await treeitem(page, "deploy").boundingBox();
  expect(deploy.x).toBeGreaterThan(context.x);

  await treeitem(page, "developer").focus();
  await page.keyboard.press("Enter");
  await expect(detail(page)).toBeVisible();
  expect(await detailPlacement(page)).toEqual({ withinWidth: true, overlapsNav: false });
});

test("cost_shown_when_recorded", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  await gotoGraph(page, seed.project_main, runId);
  await expect(graph(page).getByText("Usage not recorded yet", { exact: true })).toBeVisible();

  await page.evaluate((h) => {
    window.location.hash = h;
  }, `#poc/${seed.project_main}`);
  await expect(backlog(page)).toBeVisible();
  for (const text of await items(page).allTextContents()) {
    expect(text).not.toMatch(/Cost|Usage not recorded yet/);
  }

  // The fake cost source only lives in a reset API, so the run and the page are created again.
  seed = await control("/reset", "POST", { cost: "fake" });
  await setIdentity("owner-sub");
  await openPoc(page);
  const costRun = await startRun(page);
  await gotoGraph(page, seed.project_main, costRun);
  const view = graph(page);
  for (const line of [
    "Run cost at least $1.23",
    "Provider-reported tokens at least 12,345 in / 3,210 out",
    "API-equivalent estimate at least $1.23",
    "Allocated subscription share $0.40",
    "2 attempts without complete usage",
    "Task cost $2.47",
  ]) {
    await expect(view.getByText(line, { exact: true })).toBeVisible();
  }
  await expect(view.getByText(/without a price/)).toHaveCount(0);
  await expect(view).not.toContainText(/billed/i);
  const pullRequests = view.getByRole("list", { name: "Pull requests" });
  const pr7 = pullRequests.getByRole("listitem").filter({ hasText: "#7" });
  const pr8 = pullRequests.getByRole("listitem").filter({ hasText: "#8" });
  await expect(pr7).toContainText("$1.00");
  for (const line of [
    "Provider-reported tokens 10,000 in / 2,000 out",
    "API-equivalent estimate $1.00",
    "Allocated subscription share $0.30",
  ]) {
    await expect(pr7.getByText(line, { exact: true })).toBeVisible();
  }
  await expect(pr7).not.toContainText("at least");
  await expect(pr8).toContainText("$0.23");
  await expect(pr8).not.toContainText(/Provider-reported|API-equivalent|Allocated/);

  await page.evaluate((h) => {
    window.location.hash = h;
  }, `#poc/${seed.project_main}`);
  await expect(item(page, "T-1")).toContainText("Cost $2.47");
  await expect(item(page, "T-1").getByTitle("API-equivalent estimate")).toHaveText("Cost $2.47");
  await expect(item(page, "T-1")).not.toContainText("at least");
});

const TASKS_URL = /\/api\/v1\/projects\/[^/]+\/tasks(\?[^/]*)?$/;

// A breakdown with one of its gaps set by `changes`.
const usage = (changes) => ({
  input_tokens: 1000,
  output_tokens: 100,
  api_equivalent_usd_micros: null,
  allocated_share_usd_micros: null,
  incomplete_attempts: 0,
  unpriced_attempts: 0,
  unshared_attempts: 0,
  pricing_revisions: [],
  ...changes,
});

// Answers `url` with the body of the API after `change` rewrote it.
const rewrite = (page, url, change) =>
  page.route(url, async (route) => {
    if (route.request().method() !== "GET") return route.fallback();
    const headers = { ...route.request().headers() };
    delete headers["if-none-match"];
    const response = await route.fetch({ headers });
    const body = await response.json();
    change(body);
    await route.fulfill({ response, json: body });
  });

test("cost_amounts_flag_gaps", async ({ page }) => {
  seed = await control("/reset", "POST", { cost: "fake" });
  await setIdentity("owner-sub");
  await openPoc(page);
  const runId = await startRun(page);

  const pull = (number, usd_micros, changes) => ({
    number,
    url: `https://github.com/olympus-fixture/repo/pull/${number}`,
    usd_micros,
    ...changes,
  });
  let cost = {
    task_usd_micros: 2469134,
    run_usd_micros: 1234567,
    task_usage: usage({ unpriced_attempts: 1 }),
    run_usage: usage({ incomplete_attempts: 1 }),
    pull_requests: [
      pull(7, 1000000, { usage: usage({ incomplete_attempts: 1 }) }),
      pull(9, null),
    ],
  };
  await rewrite(page, GRAPH_URL, (body) => {
    body.cost = cost;
  });
  await gotoGraph(page, seed.project_main, runId);
  const view = graph(page);
  await expect(view.getByText("Run cost at least $1.23", { exact: true })).toBeVisible();
  await expect(view.getByText("Task cost at least $2.47", { exact: true })).toBeVisible();
  const pullRequests = view.getByRole("list", { name: "Pull requests" });
  const pr7 = pullRequests.getByRole("listitem").filter({ hasText: "#7" });
  await expect(pr7).toContainText("at least $1.00");
  await expect(view).not.toContainText("at least Usage");

  // Tokens without any amount or pull request are still usage.
  cost = {
    task_usd_micros: null,
    run_usd_micros: null,
    run_usage: usage({ incomplete_attempts: 3 }),
    pull_requests: [],
  };
  await expect(view.getByText("3 attempts without complete usage", { exact: true })).toBeVisible();
  await expect(
    view.getByText("Provider-reported tokens at least 1,000 in / 100 out", { exact: true }),
  ).toBeVisible();

  // The task list flags the amount the same way, and shows none without an amount.
  await rewrite(page, TASKS_URL, (body) => {
    const task = body.tasks.find((t) => t.task_key === "T-1");
    task.cost_usage = usage({ unpriced_attempts: 1 });
    body.tasks.push({
      ...task,
      id: "00000000-0000-7000-8000-000000000900",
      task_key: "T-900",
      cost_usd_micros: null,
    });
  });
  await page.evaluate((h) => {
    window.location.hash = h;
  }, `#poc/${seed.project_main}`);
  await expect(item(page, "T-1")).toContainText("Cost at least $2.47");
  await expect(item(page, "T-900")).toBeVisible();
  await expect(item(page, "T-900")).not.toContainText("Cost");
});


test("open_graph_link_from_run_panel", async ({ page }) => {
  await openPoc(page);
  const runId = await startRun(page);
  const openGraph = page.getByRole("link", { name: "Open graph", exact: true });
  await expect(openGraph).toBeVisible();
  await openGraph.click();
  await expect(page).toHaveURL(new RegExp(`#poc/${seed.project_main}/run/${runId}$`));
  await expect(graph(page)).toBeVisible();
});
