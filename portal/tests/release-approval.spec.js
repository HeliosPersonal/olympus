import { test, expect } from "@playwright/test";

// Production approval page (constant-learning-poc T5, AC-05), project `rust`.
const CONTROL = "http://127.0.0.1:4181";
const TARGET = "constant-learning-production";
const SOURCE_SHA = "a".repeat(40);
const DIGEST = `sha256:${"1".repeat(64)}`;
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

const approvalHash = (runId) => `#approval/${seed.project_main}/${runId}/approval`;
const chip = (page) => page.getByTestId("approval-state");
const approveButton = (page) => page.getByRole("button", { name: "Approve production deploy" });

test("inbox link opens the approval page", async ({ page }) => {
  const runId = await runReadyForApproval(page);
  await setHash(page, "#inbox");
  await page.getByRole("link", { name: "Open approval page" }).first().click();
  await expect.poll(() => new URL(page.url()).hash).toBe(approvalHash(runId));
  await expect(chip(page)).toHaveText("Ready for approval");
  await expect(page.getByText(TARGET).first()).toBeVisible();
  await expect(page.getByText(DIGEST.slice("sha256:".length, "sha256:".length + 12)).first()).toBeVisible();
  await expect(page.getByText(SOURCE_SHA).first()).toBeVisible();
  await expect(approveButton(page)).toBeVisible();
});

test("ready for approval and deployed are distinct states", async ({ page }) => {
  const runId = await runReadyForApproval(page);
  await setHash(page, approvalHash(runId));
  await expect(chip(page)).toHaveText("Ready for approval");
  await expect(chip(page)).toHaveClass(/\bapproval-state--ready_for_approval\b/);

  await approveButton(page).click();
  await expect(chip(page)).toHaveText("Approved, deploying");
  await expect(chip(page)).toHaveClass(/\bapproval-state--approved\b/);
  await expect(approveButton(page)).toHaveCount(0);

  await control("/confirm-release", "POST", { run_id: runId });
  await page.reload();
  await expect(chip(page)).toHaveText("Deployed");
  await expect(chip(page)).toHaveClass(/\bapproval-state--deployed\b/);
  await expect(approveButton(page)).toHaveCount(0);
});

test("no mutating request before the approve button", async ({ page }) => {
  const runId = await runReadyForApproval(page);
  const writes = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith("/api/v1/") && request.method() !== "GET") writes.push(request);
  });
  await setHash(page, approvalHash(runId));
  await expect(chip(page)).toHaveText("Ready for approval");
  await expect(approveButton(page)).toBeVisible();
  // A reload also renders the page from scratch without writing.
  await page.reload();
  await expect(approveButton(page)).toBeVisible();
  expect(writes.map((r) => `${r.method()} ${new URL(r.url()).pathname}`)).toEqual([]);

  const decided = page.waitForResponse((r) => r.request().method() === "POST" && /\/decision$/.test(new URL(r.url()).pathname));
  await approveButton(page).click();
  expect((await decided).status()).toBe(200);
  await expect(chip(page)).toHaveText("Approved, deploying");
  expect(writes.map((r) => `${r.method()} ${new URL(r.url()).pathname}`)).toEqual([
    `POST /api/v1/projects/${seed.project_main}/runs/${runId}/steps/approval/decision`,
  ]);
  expect(writes[0].headers()["x-csrf-token"]).toBeTruthy();
  const body = writes[0].postDataJSON();
  expect(body.decision).toBe("approved");
  expect(Object.keys(body.subject).sort()).toEqual(["image_digest", "source_sha", "target", "verification_revision"]);
  expect(body.subject).toMatchObject({ target: TARGET, image_digest: DIGEST, source_sha: SOURCE_SHA });
});

// Production rollback on the same page (constant-learning-poc T9, AC-09).
const PREVIOUS = `sha256:${"2".repeat(64)}`;
const short = (digest) => digest.slice("sha256:".length, "sha256:".length + 12);

test("approves a prepared rollback", async ({ page }) => {
  const released = await runReadyForApproval(page);
  await setHash(page, approvalHash(released));
  await approveButton(page).click();
  await expect(chip(page)).toHaveText("Approved, deploying");
  await control("/confirm-release", "POST", { run_id: released });
  const { rollback_run_id: runId } = await control("/rollback-release", "POST", { run_id: released });
  await control("/advance", "POST", { run_id: runId, node_key: "approval", result: "succeeded" });

  const writes = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith("/api/v1/") && request.method() !== "GET") writes.push(request);
  });
  await setHash(page, approvalHash(runId));
  await expect(chip(page)).toHaveText("Ready for approval");
  const button = page.getByRole("button", { name: "Approve production rollback" });
  await expect(button).toBeVisible();
  await expect(approveButton(page)).toHaveCount(0);
  const value = (label) =>
    page.locator(".approval-page dt").filter({ hasText: label }).locator("xpath=following-sibling::dd[1]");
  await expect(value("From image")).toHaveText(short(DIGEST));
  await expect(value("Image digest")).toHaveText(short(PREVIOUS));
  await expect(value(/migrations/i)).toHaveText("0");
  await expect(value(/Infisical/i)).toHaveText(/^(yes|true|compatible)$/i);
  expect(writes.map((r) => `${r.method()} ${new URL(r.url()).pathname}`)).toEqual([]);

  await button.click();
  await expect(chip(page)).toHaveText("Approved, deploying");
  expect(writes.map((r) => `${r.method()} ${new URL(r.url()).pathname}`)).toEqual([
    `POST /api/v1/projects/${seed.project_main}/runs/${runId}/steps/approval/decision`,
  ]);
  expect(writes[0].postDataJSON().subject).toMatchObject({ target: TARGET, image_digest: PREVIOUS });
});
