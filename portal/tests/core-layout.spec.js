import { test, expect } from "@playwright/test";

// The signed-in production shell (project `prototype`). Every answer is mocked; no Olympus core runs.
const MEMBER = {
  state: "member",
  member: { id: "m1", display_name: "Owner", role: "owner" },
  csrf_token: "csrf",
  auth_time: "2026-01-01T00:00:00Z",
  expires_at: "2030-01-01T00:00:00Z",
};

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("gf.locale", "en"));
  await page.setViewportSize({ width: 1600, height: 956 });
  await page.route("**/api/session", (route) => route.fulfill({ status: 404, contentType: "text/html", body: "no" }));
  await page.route("**/api/v1/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/auth/session") return route.fulfill({ json: MEMBER });
    if (path === "/api/v1/projects") {
      return route.fulfill({
        json: { projects: [{ id: "p1", slug: "constant-learning", name: "Constant Learning", role: "owner" }] },
      });
    }
    if (path.endsWith("/tasks")) return route.fulfill({ json: { tasks: [] } });
    return route.fulfill({ status: 404, json: { error: { code: "not_found", message: "not found" } } });
  });
  await page.goto("/#poc");
  await page.getByRole("radiogroup", { name: "Intake mode" }).waitFor();
});

test("the only project is named on the run page", async ({ page }) => {
  await expect(page.getByRole("region", { name: "Task intake" }).getByText("Constant Learning")).toBeVisible();
});

test("intake mode radios keep their natural size beside one-line labels", async ({ page }) => {
  for (const name of ["Form", "Free text"]) {
    const radio = page.getByRole("radio", { name, exact: true });
    expect((await radio.boundingBox()).width).toBeLessThanOrEqual(20);
    // One line of label text: a wrapped label gives a rectangle per line.
    const lines = await radio.locator("xpath=..").evaluate((label) => {
      const range = document.createRange();
      range.selectNodeContents(label.lastChild);
      return range.getClientRects().length;
    });
    expect(lines).toBe(1);
  }
});

test("the language switcher sits at the right of the header", async ({ page }) => {
  const box = await page.getByRole("combobox", { name: "Language" }).boundingBox();
  expect(box.x + box.width).toBeGreaterThan(1600 - 120);
});
