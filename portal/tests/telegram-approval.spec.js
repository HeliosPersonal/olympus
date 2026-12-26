import { test, expect } from "@playwright/test";

// The page that the Telegram production message links to (owner-channel T6, AC-06), project `rust`.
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

test.setTimeout(120000);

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

test.beforeEach(async ({ page }) => {
  seed = await control("/reset", "POST");
  await control("/identity", "POST", { subject: "owner-sub" });
  await page.addInitScript(() => localStorage.setItem("gf.locale", "en"));
});

async function setHash(page, hash) {
  await page.evaluate((h) => {
    window.location.hash = h;
  }, hash);
}

// Signs in to the portal and the core, and leaves the Rust run screen open.
async function openPoc(page) {
  const hash = `#poc/${seed.project_main}`;
  await page.goto("/");
  const landing = page.getByRole("button", { name: "Sign in", exact: true });
  await expect(landing.or(page.locator("aside"))).toBeVisible();
  if (await landing.isVisible()) await landing.click();
  await expect(page.locator("aside")).toBeVisible();
  await setHash(page, hash);
  const ready = page.getByRole("button", { name: "Start run", exact: true });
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

// A run whose `approval` step waits and which has a qualified candidate.
async function runReadyForApproval(page) {
  await openPoc(page);
  const created = page.waitForResponse(
    (r) => /\/projects\/[^/]+\/runs$/.test(new URL(r.url()).pathname) && r.request().method() === "POST",
  );
  await page.getByRole("button", { name: "Start run" }).click();
  const response = await created;
  expect(response.status()).toBe(201);
  const runId = (await response.json()).run.id;
  for (const [node_key, result] of TO_APPROVAL) {
    await control("/advance", "POST", { run_id: runId, node_key, result });
  }
  await control("/seed-release", "POST", { run_id: runId });
  await control("/advance", "POST", { run_id: runId, node_key: "approval", result: "succeeded" });
  return runId;
}

const PHONE = { width: 390, height: 844 };
const approvalHash = (runId) => `#approval/${seed.project_main}/${runId}/approval`;
const chip = (page) => page.getByTestId("approval-state");
const approveButton = (page) => page.getByRole("button", { name: "Approve production deploy" });

// Opens the link of the message as a phone does: a fresh load of the exact hash.
async function openFromMessage(page, runId) {
  await page.setViewportSize(PHONE);
  await page.goto("about:blank");
  await page.goto(`/${approvalHash(runId)}`);
  await expect.poll(() => new URL(page.url()).hash).toBe(approvalHash(runId));
  await expect(chip(page)).toHaveText("Ready for approval");
}

test("approval link opens the exact page and approves", async ({ page }) => {
  const runId = await runReadyForApproval(page);
  await openFromMessage(page, runId);
  await approveButton(page).click();
  await expect(chip(page)).toHaveText("Approved, deploying");
});

test("expired session asks to sign in again", async ({ page }) => {
  const runId = await runReadyForApproval(page);
  await openFromMessage(page, runId);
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
