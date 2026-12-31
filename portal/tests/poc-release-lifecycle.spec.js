import { test, expect } from "@playwright/test";

// The lifecycle of one release with the browser closed between the owner's visits
// (constant-learning-poc T10, AC-10), project `rust`.
const CONTROL = "http://127.0.0.1:4181";
const TO_APPROVAL = [
  ["context", "succeeded"],
  ["analysis", "succeeded"],
  ["developer", "succeeded"],
  ["qa", "succeeded"],
  ["join_dev_qa", "succeeded"],
  ["oracle_review", "succeeded"],
  ["oracle_gate", "gate_passed"],
  ["ci", "succeeded"],
];

test.setTimeout(180000);

let seed;

async function control(path, method = "GET", body) {
  const response = await fetch(`${CONTROL}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(40000),
  });
  const text = await response.text();
  expect(response.ok, `${method} ${path} -> ${response.status} ${text}`).toBe(true);
  return text ? JSON.parse(text) : null;
}

async function setHash(page, hash) {
  await page.evaluate((h) => {
    window.location.hash = h;
  }, hash);
}

// Signs in to the portal and the core, and leaves the Tasks screen open.
async function openPoc(page) {
  const hash = `#poc/${seed.project_main}`;
  await page.goto("/");
  const landing = page.getByRole("button", { name: "Sign in", exact: true });
  await expect(landing.or(page.locator("aside"))).toBeVisible();
  if (await landing.isVisible()) await landing.click();
  await expect(page.locator("aside")).toBeVisible();
  await setHash(page, hash);
  // Not "Start run": a task with a live run does not offer it.
  const ready = page.getByRole("list", { name: "Task list" });
  const signIn = page.getByRole("link", { name: "Sign in", exact: true });
  await expect(signIn.or(ready)).toBeVisible();
  if (await signIn.isVisible()) {
    await signIn.click();
    await page.waitForURL(/#poc/);
    const demo = page.getByRole("button", { name: "Sign in", exact: true });
    if (await demo.isVisible().catch(() => false)) await demo.click();
    await setHash(page, hash);
  }
  await expect(ready).toBeVisible();
}

const approvalHash = (runId) => `#approval/${seed.project_main}/${runId}/approval`;
const chip = (page) => page.getByTestId("approval-state");
const approveButton = (page) => page.getByRole("button", { name: "Approve production deploy" });

// A new browser with no state of an earlier visit. It is closed when `visit` ends.
async function withBrowser(browser, visit) {
  const context = await browser.newContext();
  try {
    await context.addInitScript(() => localStorage.setItem("gf.locale", "en"));
    const page = await context.newPage();
    await openPoc(page);
    await visit(page);
  } finally {
    await context.close();
  }
  expect(browser.contexts(), "no page is left open").toHaveLength(0);
}

test("the lifecycle proceeds with the browser closed", async ({ browser }) => {
  seed = await control("/reset", "POST");
  await control("/identity", "POST", { subject: "owner-sub" });

  let runId;
  await withBrowser(browser, async (page) => {
    const created = page.waitForResponse(
      (r) => /\/projects\/[^/]+\/runs$/.test(new URL(r.url()).pathname) && r.request().method() === "POST",
    );
    await page.getByRole("button", { name: "Start run" }).click();
    const response = await created;
    expect(response.status()).toBe(201);
    runId = (await response.json()).run.id;
  });

  for (const [node_key, result] of TO_APPROVAL) {
    await control("/advance", "POST", { run_id: runId, node_key, result });
  }
  await control("/seed-release", "POST", { run_id: runId });
  await control("/advance", "POST", { run_id: runId, node_key: "approval", result: "succeeded" });

  await withBrowser(browser, async (page) => {
    await setHash(page, approvalHash(runId));
    await expect(chip(page)).toHaveText("Ready for approval");
    await control("/age-session", "POST", { seconds: 700 });

    await approveButton(page).click();
    const again = page.getByRole("link", { name: "Sign in again to approve" });
    await expect(again).toHaveAttribute("href", /[?&]reauth=1&/);
    await expect(chip(page)).toHaveText("Ready for approval");

    await again.click();
    await page.waitForURL((url) => url.pathname === "/" && url.hash === approvalHash(runId));
    await approveButton(page).click();
    await expect(chip(page)).toHaveText("Approved, deploying");
  });

  await control("/confirm-release", "POST", { run_id: runId });
  const { rollback_run_id: rollbackId } = await control("/rollback-release", "POST", { run_id: runId });
  await control("/advance", "POST", { run_id: rollbackId, node_key: "approval", result: "succeeded" });

  await withBrowser(browser, async (page) => {
    const writes = [];
    page.on("request", (request) => {
      const path = new URL(request.url()).pathname;
      if (path.startsWith("/api/v1/") && !path.startsWith("/api/v1/auth/") && request.method() !== "GET") {
        writes.push(`${request.method()} ${path}`);
      }
    });
    await setHash(page, approvalHash(runId));
    await expect(chip(page)).toHaveText("Deployed");
    await expect(approveButton(page)).toHaveCount(0);

    await setHash(page, approvalHash(rollbackId));
    await expect(chip(page)).toHaveText("Ready for approval");
    await expect(page.getByRole("button", { name: "Approve production rollback" })).toBeVisible();
    expect(writes).toEqual([]);
  });
});
