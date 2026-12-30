import { test, expect } from "@playwright/test";
import { mockCore, MEMBER } from "./core-mock.js";

// The Access screen of the signed-in production portal (project `prototype`).
const OBSERVER = { ...MEMBER, member: { id: "m2", display_name: "Oleh Observer", role: "observer" } };
const PREFERENCES = {
  locale: "en",
  timezone: "Europe/Kyiv",
  quiet_start: "22:00",
  quiet_end: "08:00",
  digest_time: "09:00",
};
const routes = {
  "GET /api/v1/owner-channel/preferences": { json: PREFERENCES },
  "POST /api/v1/owner-channel/preferences": (route) => route.fulfill({ json: route.request().postDataJSON() }),
};
const content = (page) => page.locator(".content");
const shell = (page) => page.locator(".shell");

test("shows the signed-in member, the provider and when the session ends", async ({ page }) => {
  const core = await mockCore(page, { routes });
  await page.goto("/#access");
  await expect(content(page).getByRole("heading", { name: "Olha Owner" })).toBeVisible();
  await expect(content(page).locator("dl")).toContainText("Owner");
  await expect(content(page).locator("dl")).toContainText("Keycloak");
  await expect(content(page).locator("dl")).toContainText("Session ends");
  await expect(content(page).locator("dl")).toContainText("2030");
  await expect(content(page).getByRole("columnheader", { name: "Owner" })).toBeVisible();
  await expect(content(page).getByRole("columnheader", { name: "Observer" })).toBeVisible();
  await expect(content(page)).not.toContainText(/demo|Admin|Reader/i);
  await expect(page.getByRole("note")).toHaveCount(0);
  expect(core.requested.filter((path) => /^\/api\/(workspace|login|logout)/.test(path))).toEqual([]);
});

test("an observer is named Observer", async ({ page }) => {
  await mockCore(page, { session: OBSERVER, routes });
  await page.goto("/#access");
  await expect(content(page).getByRole("heading", { name: "Oleh Observer" })).toBeVisible();
  await expect(content(page).locator("dl")).toContainText("Observer");
  await expect(content(page).locator("dl")).not.toContainText("Owner");
});

test("sign out on the screen ends the session", async ({ page }) => {
  const core = await mockCore(page, { routes });
  await page.goto("/#access");
  await content(page).getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("link", { name: "Sign in", exact: true })).toBeVisible();
  expect(core.posts.map((post) => post.path)).toEqual(["/api/v1/auth/logout"]);
});

test("the language stays after a reload and is saved for the bot", async ({ page }) => {
  const core = await mockCore(page, { routes });
  await page.goto("/#access");
  await content(page).getByRole("combobox", { name: "Language" }).selectOption("uk");
  await expect(content(page)).toContainText("Особисті налаштування");
  await expect
    .poll(() => core.posts.find((post) => post.path === "/api/v1/owner-channel/preferences")?.body)
    .toEqual({ ...PREFERENCES, locale: "uk" });
  await page.reload();
  await expect(content(page)).toContainText("Особисті налаштування");
  await expect(content(page).getByRole("columnheader", { name: "Спостерігач" })).toBeVisible();
});

test("motion and density apply to the shell and stay per member", async ({ page }) => {
  await mockCore(page, { routes });
  await page.goto("/#access");
  await content(page).getByRole("combobox", { name: "Row density" }).selectOption("compact");
  await content(page).getByRole("combobox", { name: "Motion" }).selectOption("reduced");
  await expect(shell(page)).toHaveAttribute("data-density", "compact");
  await expect(shell(page)).toHaveAttribute("data-motion", "reduced");
  await page.reload();
  await expect(shell(page)).toHaveAttribute("data-density", "compact");
  await expect(shell(page)).toHaveAttribute("data-motion", "reduced");
  const stored = await page.evaluate(() => JSON.parse(localStorage.getItem("gf.prefs.m1")));
  expect(stored).toMatchObject({ density: "compact", motion: "reduced" });
});
