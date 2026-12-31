import { test, expect } from "@playwright/test";
import { mockCore, MEMBER } from "./core-mock.js";
import { DEFAULT_GRAPH } from "./core-workflow.data.js";

// Role profiles in the production portal (project `prototype`).
const URI = "/api/v1/projects/p1/profiles";
const profile = {
  profile_key: "developer",
  revision: 3,
  client: "claude_code",
  model: "claude-sonnet-5",
  effort: "medium",
  instructions: "Implement the brief.",
  tools: ["read", "edit"],
  budget: { max_turns: 20, max_tokens: null, max_wall_ms: 600000, max_run_tokens: null },
};
const ROLES = ["explorer", "analyst", "developer", "qa", "oracle"];

async function withProfiles(page, { refuse, session } = {}) {
  let developer = profile;
  const roles = () => ROLES.map((role) => ({ role, profile: role === "developer" ? developer : null }));
  return mockCore(page, {
    session,
    routes: {
      [`GET ${URI}`]: (route) => route.fulfill({ json: { roles: roles() } }),
      [`POST ${URI}/developer`]: (route) => {
        if (refuse) return route.fulfill(refuse);
        const { expected_revision: _, ...edit } = route.request().postDataJSON();
        developer = { ...developer, ...edit, revision: developer.revision + 1 };
        return route.fulfill({ status: 201, json: { role: "developer", profile: developer } });
      },
      "GET /api/v1/projects/p1/workflow": { json: { revision: 1, graph: DEFAULT_GRAPH } },
    },
  });
}
const sheet = (page) => page.locator(".profile-sheet");

test("the latest profile of a role is shown with its tools and budget", async ({ page }) => {
  await withProfiles(page);
  await page.goto("/#agents");
  await expect(page.locator(".role-row")).toHaveCount(5);
  await expect(sheet(page).getByLabel("Model")).toHaveValue("claude-sonnet-5");
  await expect(sheet(page).getByLabel("Instructions")).toHaveValue("Implement the brief.");
  await expect(sheet(page)).toContainText("Revision 3");
  await expect(sheet(page)).toContainText("Claude Code");
  await expect(sheet(page)).toContainText("read, edit");
  await expect(sheet(page)).toContainText("20 turns");
  await expect(page.locator(".content")).not.toContainText(/Codex|Local runtime|Custom adapter/);
});

test("an edit is saved as the next revision", async ({ page }) => {
  const core = await withProfiles(page);
  await page.goto("/#agents");
  await sheet(page).getByLabel("Model").fill("claude-haiku-4-5");
  await sheet(page).getByLabel("Effort").selectOption("high");
  await sheet(page).getByRole("button", { name: "Save profile" }).click();
  await expect(sheet(page)).toContainText("Revision 4");
  await expect(sheet(page)).toContainText("applies from the next agent attempt, including running runs");
  expect(core.posts).toEqual([
    {
      path: `${URI}/developer`,
      csrf: "csrf",
      body: { expected_revision: 3, model: "claude-haiku-4-5", effort: "high", instructions: "Implement the brief." },
    },
  ]);
});

test("the sheet says when an edit takes effect, in both languages", async ({ page }) => {
  await withProfiles(page);
  await page.goto("/#agents");
  await expect(sheet(page)).toContainText("Applies from the next agent attempt, including running runs.");
  await expect(sheet(page)).not.toContainText("new runs");
  await page.getByRole("combobox", { name: "Language" }).selectOption("uk");
  await expect(sheet(page)).toContainText("Діє з наступної спроби агента, зокрема в запущених runs.");
  await expect(sheet(page)).not.toContainText("нових запусків");
});

test("a conflict is shown and the draft stays", async ({ page }) => {
  await withProfiles(page, {
    refuse: { status: 409, json: { error: { code: "revision_conflict", message: "x", current_revision: 9 } } },
  });
  await page.goto("/#agents");
  await sheet(page).getByLabel("Instructions").fill("Mine.");
  await sheet(page).getByRole("button", { name: "Save profile" }).click();
  await expect(page.getByRole("alert")).toContainText("Another profile revision was published");
  await expect(sheet(page).getByLabel("Instructions")).toHaveValue("Mine.");
});

test("a role without a profile is read-only and says why", async ({ page }) => {
  await withProfiles(page);
  await page.goto("/#agents");
  await page.locator(".role-row").filter({ hasText: "Test engineer" }).click();
  await expect(sheet(page)).toContainText("No profile is published for this role");
  await expect(sheet(page).locator("input, textarea, select")).toHaveCount(0);
  await expect(sheet(page).getByRole("button", { name: "Save profile" })).toHaveCount(0);
});

test("the notice of a missing profile keeps the sheet's inset", async ({ page }) => {
  await withProfiles(page);
  await page.goto("/#agents");
  await page.locator(".role-row").filter({ hasText: "Test engineer" }).click();
  const textLeft = await sheet(page)
    .getByText("No profile is published for this role")
    .evaluate((node) => {
      const range = document.createRange();
      range.selectNodeContents(node);
      return range.getBoundingClientRect().left;
    });
  const headLeft = (await sheet(page).locator(".symbol-square").boundingBox()).x;
  expect(Math.abs(textLeft - headLeft)).toBeLessThanOrEqual(1);
});

test("an observer reads the profile and cannot save it", async ({ page }) => {
  await withProfiles(page, { session: { ...MEMBER, member: { ...MEMBER.member, role: "observer" } } });
  await page.goto("/#agents");
  await expect(sheet(page).getByLabel("Model")).toBeDisabled();
  await expect(sheet(page).getByRole("button", { name: "Save profile" })).toHaveCount(0);
});

test("the builder names the model of each agent block", async ({ page }) => {
  await withProfiles(page);
  await page.goto("/#builder");
  await expect(page.locator(".canvasblock").filter({ hasText: /^Development/ })).toContainText("claude-sonnet-5");
});
