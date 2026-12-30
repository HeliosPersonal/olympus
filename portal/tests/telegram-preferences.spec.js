import { test, expect } from "@playwright/test";

// Bot settings and resume in the portal (owner-channel T4, AC-04), project `rust`.
const CONTROL = "http://127.0.0.1:4181";
const TELEGRAM_USER = 424242;

test.setTimeout(120000);

async function control(path, method = "GET", body) {
  const response = await fetch(`${CONTROL}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(60000),
  });
  const text = await response.text();
  expect(response.ok, `${method} ${path} -> ${response.status} ${text}`).toBe(true);
  return text ? JSON.parse(text) : null;
}

const setIdentity = (subject) => control("/identity", "POST", { subject });

test.beforeEach(async ({ page }) => {
  await control("/reset", "POST");
  await setIdentity("owner-sub");
  await page.addInitScript(() => localStorage.setItem("gf.locale", "en"));
});

const screen = (page) => page.getByRole("region", { name: "Telegram account", exact: true });
const button = (page, name) => screen(page).getByRole("button", { name, exact: true });

// A fresh sign-in, then `#telegram` with the Telegram screen visible.
async function openTelegram(page) {
  await page.goto("/");
  const landing = page.getByRole("button", { name: "Sign in", exact: true });
  await expect(landing.or(page.locator("aside"))).toBeVisible();
  if (await landing.isVisible()) await landing.click();
  await expect(page.locator("aside")).toBeVisible();
  await page.evaluate(() => {
    window.location.hash = "#telegram";
  });
  const signIn = page.getByRole("link", { name: "Sign in", exact: true });
  const settled = screen(page).getByText(/^Channel: |Only the owner can link Telegram/);
  await expect(signIn.or(settled)).toBeVisible();
  if (await signIn.isVisible()) {
    await signIn.click();
    await page.waitForURL(/#telegram/);
    const demo = page.getByRole("button", { name: "Sign in", exact: true });
    await expect(demo.or(page.locator("aside"))).toBeVisible();
    if (await demo.isVisible()) await demo.click();
    await page.evaluate(() => {
      window.location.hash = "#telegram";
    });
  }
  await expect(settled).toBeVisible();
}

async function createCode(page) {
  await button(page, "Create link code").click();
  const code = screen(page).getByTestId("link-code");
  await expect(code).toHaveText(/^[A-Za-z0-9_-]{22}$/);
  return code.textContent();
}

// The owner sends `/start <code>` to the bot, then reloads the binding.
async function pendingBinding(page) {
  await openTelegram(page);
  const code = await createCode(page);
  const reply = await control("/bot-update", "POST", {
    update_id: 1,
    kind: "message",
    from_user_id: TELEGRAM_USER,
    chat_id: TELEGRAM_USER,
    chat_type: "private",
    text: `/start ${code}`,
    display_name: "Olena Test",
    callback_data: null,
    callback_query_id: null,
    message_id: 1,
    reply_to_message_id: null,
    date: Math.floor(Date.now() / 1000),
  });
  expect(reply.outcome).toBe("handled");
  await button(page, "Refresh").click();
  await expect(screen(page).getByText("Pending: Olena Test", { exact: true })).toBeVisible();
}

async function linkedBinding(page) {
  await pendingBinding(page);
  await button(page, "Confirm link").click();
  await expect(screen(page).getByText("Linked to Olena Test", { exact: true })).toBeVisible();
}

let updateId = 1;

async function bot(extra) {
  updateId += 1;
  const reply = await control("/bot-update", "POST", {
    update_id: updateId,
    kind: "message",
    from_user_id: TELEGRAM_USER,
    chat_id: TELEGRAM_USER,
    chat_type: "private",
    text: null,
    display_name: "Olena Test",
    callback_data: null,
    callback_query_id: null,
    message_id: updateId,
    reply_to_message_id: null,
    date: Math.floor(Date.now() / 1000),
    ...extra,
  });
  expect(reply.outcome).toBe("handled");
  return reply.replies;
}

test("saves language and quiet hours", async ({ page }) => {
  await openTelegram(page);
  await page.getByLabel("Bot language").selectOption({ label: "Українська" });
  await page.getByLabel("Quiet hours start").fill("23:00");
  await page.getByLabel("Quiet hours end").fill("07:00");
  await page.getByLabel("Digest time").fill("09:30");
  await page.getByLabel("Time zone").selectOption("Europe/Kyiv");
  const saved = page.waitForResponse(
    (r) => r.url().endsWith("/api/v1/owner-channel/preferences") && r.request().method() === "POST",
  );
  await button(page, "Save settings").click();
  expect((await saved).status()).toBe(200);

  await page.reload();
  await expect(page.getByLabel("Bot language")).toHaveValue("uk");
  await expect(page.getByLabel("Quiet hours start")).toHaveValue("23:00");
  await expect(page.getByLabel("Quiet hours end")).toHaveValue("07:00");
  await expect(page.getByLabel("Digest time")).toHaveValue("09:30");
  await expect(page.getByLabel("Time zone")).toHaveValue("Europe/Kyiv");
});

test("resumes all work and one run", async ({ page }) => {
  const seed = await control("/seed");
  await linkedBinding(page);
  await page.evaluate((id) => {
    window.location.hash = `#poc/${id}`;
  }, seed.project_main);
  await page.getByRole("button", { name: "Start run", exact: true }).click();
  await expect(page.getByRole("table").locator("tbody tr")).toHaveCount(10);

  const [list] = await bot({ text: "/runs" });
  const pause = list.buttons.flat().find((b) => b.text.startsWith("Pause "));
  await bot({ kind: "callback_query", callback_data: pause.data, callback_query_id: "cb-1" });
  await bot({ text: "/pause" });

  await openTelegram(page);
  await button(page, "Resume all work").click();
  await expect(button(page, "Resume all work")).toHaveCount(0);

  await page.evaluate(() => {
    window.location.hash = "#inbox";
  });
  const resume = page.getByRole("button", { name: "Resume run", exact: true });
  const resumed = page.waitForResponse((r) => /\/runs\/[^/]+\/resume$/.test(new URL(r.url()).pathname));
  await resume.click();
  expect((await resumed).status()).toBe(200);
  await expect(resume).toHaveCount(0);
});
