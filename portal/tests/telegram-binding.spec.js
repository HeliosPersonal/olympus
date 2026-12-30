import { test, expect } from "@playwright/test";

// Telegram binding in the portal (owner-channel T2, AC-02), project `rust`.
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

test("owner creates a link code", async ({ page }) => {
  await openTelegram(page);
  await expect(screen(page).getByText("No Telegram link", { exact: true })).toBeVisible();
  await expect(screen(page).getByText("Channel: the bot has not connected yet", { exact: true })).toBeVisible();
  const code = await createCode(page);
  await expect(screen(page).getByText(/^Expires at \d{1,2}:\d{2}:\d{2}/)).toBeVisible();
  await expect(screen(page).getByRole("link", { name: "Open in Telegram", exact: true })).toHaveAttribute(
    "href",
    `https://t.me/olympus_test_bot?start=${code}`,
  );
});

test("bot update makes the binding pending and owner confirms", async ({ page }) => {
  await pendingBinding(page);
  await expect(button(page, "Reject")).toBeVisible();
  await button(page, "Confirm link").click();
  await expect(screen(page).getByText("Linked to Olena Test", { exact: true })).toBeVisible();
  await expect(button(page, "Unlink")).toBeVisible();
});

test("owner unlinks", async ({ page }) => {
  await linkedBinding(page);
  await button(page, "Unlink").click();
  await expect(screen(page).getByText("No Telegram link", { exact: true })).toBeVisible();
});

test("observer cannot link", async ({ page }) => {
  await setIdentity("observer-sub");
  await openTelegram(page);
  await expect(screen(page).getByText("Only the owner can link Telegram", { exact: true })).toBeVisible();
  await expect(screen(page).getByRole("button")).toHaveCount(0);
});
