import { test, expect } from "@playwright/test";

// Production sign-in: the API serves the built portal, so there is no `/api/session` (project `prototype`).
// Every answer is mocked; no Olympus core runs.
const MEMBER = {
  state: "member",
  member: { id: "m1", display_name: "Owner", role: "owner" },
  csrf_token: "csrf-member",
  auth_time: "2026-01-01T00:00:00Z",
  expires_at: "2026-01-01T12:00:00Z",
};
const UNCLAIMED = { state: "unclaimed", csrf_token: "csrf-unclaimed" };
const PROTOTYPE_ROUTES = ["/api/workspace", "/api/login", "/api/logout", "/api/telemetry"];

const failure = (status, code, message = code) => ({ status, json: { error: { code, message } } });

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("gf.locale", "en"));
});

// Core mode: `/api/session` is a 404 HTML page and only `/api/v1/**` answers. `core.session` is
// null when signed out; `core.claim` is what the claim request answers.
async function mockCore(page, session, claim) {
  const core = { session, claim, posts: [], requested: [] };
  page.on("request", (request) => core.requested.push(new URL(request.url()).pathname));
  await page.route("**/api/session", (route) =>
    route.fulfill({ status: 404, contentType: "text/html", body: "<!doctype html><title>Not found</title>" }),
  );
  await page.route("**/api/v1/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (request.method() === "POST") {
      core.posts.push({ path, csrf: (await request.allHeaders())["x-csrf-token"] });
    }
    if (path === "/api/v1/auth/session") {
      return route.fulfill(core.session ? { json: core.session } : failure(401, "unauthenticated"));
    }
    if (path === "/api/v1/auth/logout") {
      core.session = null;
      return route.fulfill({ status: 204 });
    }
    if (path === "/api/v1/auth/claim-owner") {
      if (core.claim.status === 201) core.session = MEMBER;
      return route.fulfill(core.claim);
    }
    if (path === "/api/v1/projects") return route.fulfill({ json: { projects: [] } });
    if (path === "/api/v1/inbox") return route.fulfill({ json: { items: [] } });
    if (path === "/api/v1/owner-channel/binding") {
      return route.fulfill({ json: { binding: null, channel: { state: "disabled" } } });
    }
    return route.fulfill(failure(404, "not_found"));
  });
  return core;
}

const signInLink = (page) => page.getByRole("link", { name: "Sign in", exact: true });
const button = (page, name) => page.getByRole("button", { name, exact: true });
const navLink = (page, name) => page.locator("aside").getByRole("link", { name, exact: true });
const overview = (page) => page.getByRole("heading", { level: 1, name: "Control room" });
const screen = (page, name) => page.getByRole("region", { name, exact: true });
const prototypeCalls = (core) => core.requested.filter((path) => PROTOTYPE_ROUTES.includes(path));

async function expectSignedOut(page, returnTo) {
  await expect(signInLink(page)).toHaveAttribute(
    "href",
    `/api/v1/auth/login?return_to=${encodeURIComponent(returnTo)}`,
  );
  await expect(page.locator('input[type="password"]')).toHaveCount(0);
}

test("signed out shows a Sign in link to the core login and no password field", async ({ page }) => {
  const core = await mockCore(page, null);
  await page.goto("/");
  await expectSignedOut(page, "/");
  await expect(navLink(page, "Task intake")).toHaveCount(0);
  expect(prototypeCalls(core)).toEqual([]);
});

test("signed out keeps the hash in the login return address", async ({ page }) => {
  await mockCore(page, null);
  await page.goto("/#inbox");
  await expectSignedOut(page, "/#inbox");
});

test("an unclaimed session can claim the owner and then sees the member view", async ({ page }) => {
  const core = await mockCore(page, UNCLAIMED, {
    status: 201,
    json: { member: { id: "m1", display_name: "Owner", role: "owner" } },
  });
  await page.goto("/");
  await expect(button(page, "Sign out")).toBeVisible();
  await button(page, "Claim owner").click();
  await expect(navLink(page, "Task intake")).toBeVisible();
  await expect(overview(page)).toBeVisible();
  await expect(button(page, "Claim owner")).toHaveCount(0);
  expect(core.posts).toEqual([{ path: "/api/v1/auth/claim-owner", csrf: "csrf-unclaimed" }]);
  expect(prototypeCalls(core)).toEqual([]);
});

for (const [status, code, message] of [
  [403, "claim_not_allowed", "This account is not allowed to claim the owner"],
  [409, "owner_already_claimed", "The owner is already claimed"],
]) {
  test(`a refused claim (${status} ${code}) shows a readable error`, async ({ page }) => {
    await mockCore(page, UNCLAIMED, failure(status, code, message));
    await page.goto("/");
    await button(page, "Claim owner").click();
    await expect(page.getByRole("alert")).toContainText(/owner|claim/i);
    await expect(page.getByRole("alert")).not.toContainText(/JSON|undefined|\[object/);
    await expect(navLink(page, "Task intake")).toHaveCount(0);
  });
}

test("an unclaimed session can sign out", async ({ page }) => {
  const core = await mockCore(page, UNCLAIMED);
  await page.goto("/");
  await button(page, "Sign out").click();
  await expectSignedOut(page, "/");
  expect(core.posts).toEqual([{ path: "/api/v1/auth/logout", csrf: "csrf-unclaimed" }]);
});

test("a member moves between the screens; default and unknown hashes show Overview", async ({ page }) => {
  const core = await mockCore(page, MEMBER);
  await page.goto("/");
  await expect(overview(page)).toBeVisible();
  await expect(signInLink(page)).toHaveCount(0);

  await navLink(page, "Decision inbox").click();
  await expect(page).toHaveURL(/#inbox$/);
  await expect(screen(page, "Decision inbox")).toBeVisible();

  await navLink(page, "Telegram").click();
  await expect(page).toHaveURL(/#telegram$/);
  await expect(screen(page, "Telegram account")).toBeVisible();

  await navLink(page, "Task intake").click();
  await expect(page).toHaveURL(/#poc$/);
  await expect(screen(page, "Task intake")).toBeVisible();

  await navLink(page, "Decision inbox").click();
  await page.evaluate(() => {
    location.hash = "#no-such-screen";
  });
  await expect(overview(page)).toBeVisible();
  await expect(screen(page, "Decision inbox")).toHaveCount(0);
  expect(prototypeCalls(core)).toEqual([]);
});

test("a member signs out with the CSRF token and returns to the signed-out view", async ({ page }) => {
  const core = await mockCore(page, MEMBER);
  await page.goto("/");
  await button(page, "Sign out").click();
  await expectSignedOut(page, `/${await page.evaluate(() => location.hash)}`);
  await expect(navLink(page, "Task intake")).toHaveCount(0);
  expect(core.posts).toEqual([{ path: "/api/v1/auth/logout", csrf: "csrf-member" }]);
  expect(prototypeCalls(core)).toEqual([]);
});

// Guards: these hold before core mode exists and must keep holding.
test("a 200 /api/session still shows the prototype login", async ({ page }) => {
  await page.route("**/api/session", (route) => route.fulfill({ json: { demo: true } }));
  await page.goto("/");
  await expect(button(page, "Sign in")).toBeVisible();
  await expect(page.getByLabel("Password")).toBeVisible();
  await expect(signInLink(page)).toHaveCount(0);
});

for (const [name, answer] of [
  ["a 503 from /api/session", (route) => route.fulfill(failure(503, "unavailable"))],
  ["a network error on /api/session", (route) => route.abort("connectionrefused")],
]) {
  test(`${name} does not switch to core mode`, async ({ page }) => {
    const requested = [];
    page.on("request", (request) => requested.push(new URL(request.url()).pathname));
    await page.route("**/api/session", answer);
    await page.goto("/");
    await expect(page.getByRole("alert")).toBeVisible();
    await expect(signInLink(page)).toHaveCount(0);
    expect(requested.filter((path) => path.startsWith("/api/v1/"))).toEqual([]);
  });
}
