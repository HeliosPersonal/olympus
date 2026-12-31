import { test, expect } from "@playwright/test";

// The signed-in production shell explains its fields (project `prototype`). Every answer is mocked.
const MEMBER = {
  state: "member",
  member: { id: "m1", display_name: "Owner", role: "owner" },
  csrf_token: "csrf",
  auth_time: "2026-01-01T00:00:00Z",
  expires_at: "2030-01-01T00:00:00Z",
};
const PREFERENCES = { locale: "en", timezone: "UTC", quiet_start: "22:00", quiet_end: "08:00", digest_time: "08:00" };

async function open(page, hash, channel = "unknown") {
  await page.addInitScript(() => localStorage.setItem("gf.locale", "en"));
  await page.route("**/api/session", (route) => route.fulfill({ status: 404, contentType: "text/html", body: "no" }));
  await page.route("**/api/v1/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/auth/session") return route.fulfill({ json: MEMBER });
    if (path === "/api/v1/projects") {
      return route.fulfill({ json: { projects: [{ id: "p1", slug: "cl", name: "Constant Learning", role: "owner" }] } });
    }
    if (path.endsWith("/tasks")) return route.fulfill({ json: { tasks: [] } });
    if (path === "/api/v1/inbox") return route.fulfill({ json: { items: [] } });
    if (path === "/api/v1/owner-channel/binding") {
      return route.fulfill({ json: { binding: null, channel: { state: channel, reason: null, updated_at: MEMBER.auth_time } } });
    }
    if (path === "/api/v1/owner-channel/binding/code") {
      return route.fulfill({ status: 201, json: { code: "abc123", expires_at: "2030-01-01T00:00:00Z", start_url: null } });
    }
    if (path === "/api/v1/owner-channel/preferences") return route.fulfill({ json: PREFERENCES });
    if (path === "/api/v1/owner-channel/pause") return route.fulfill({ json: { paused: false } });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not found" } } });
  });
  await page.goto("/" + hash);
}

const region = (page, name) => page.getByRole("region", { name, exact: true });

test("Telegram explains how to link and says the bot has not connected", async ({ page }) => {
  await open(page, "#telegram");
  const screen = region(page, "Telegram account");
  await expect(screen.getByRole("list", { name: "How to link Telegram" }).getByRole("listitem")).toHaveCount(3);
  await expect(screen.getByText("Channel: the bot has not connected yet", { exact: true })).toBeVisible();
  await expect(screen.getByText(/link code will not work until the bot connects/)).toBeVisible();
  await screen.getByRole("button", { name: "Create link code", exact: true }).click();
  await expect(screen.getByText("/start abc123", { exact: true })).toBeVisible();
});

test("a connected bot gives no warning", async ({ page }) => {
  await open(page, "#telegram", "ok");
  const screen = region(page, "Telegram account");
  await expect(screen.getByText("Channel: connected", { exact: true })).toBeVisible();
  await expect(screen.getByText(/link code will not work/)).toHaveCount(0);
});

test("the time zone is chosen from a list and the settings are explained", async ({ page }) => {
  await open(page, "#telegram");
  const zone = page.getByRole("combobox", { name: "Time zone" });
  await expect(zone).toHaveValue("UTC");
  await zone.selectOption("Europe/Kyiv");
  await expect(page.getByText(/During quiet hours/)).toBeVisible();
  await expect(page.getByText(/daily summary/)).toBeVisible();
});

test("the run page and the inbox say what they are for", async ({ page }) => {
  await open(page, "#poc");
  await expect(region(page, "Task intake").getByText(/fill in its brief, queue it, then start it/)).toBeVisible();
  await expect(region(page, "Task intake").getByText(/Nothing runs until you start the task/)).toBeVisible();
  await page.goto("/#inbox");
  await expect(region(page, "Decision inbox").getByText(/waiting for your decision/)).toBeVisible();
});
