import { test, expect } from "@playwright/test";
import { mockCore, MEMBER, PROJECTS } from "./core-mock.js";

// Members on the Access screen (project `prototype`).
const projects = [...PROJECTS, { id: "p2", slug: "shop", name: "Shop" }];
const OWNER = { id: "m1", display_name: "Olha Owner", role: "owner", status: "active", project_ids: [] };
const ANNA = { id: "m2", display_name: "Anna", role: "observer", status: "active", project_ids: ["p1"] };
const LIST = "GET /api/v1/members";

function workspace(extra = {}) {
  const state = { members: [OWNER, ANNA] };
  const routes = {
    [LIST]: (route) => route.fulfill({ json: { members: state.members } }),
    "POST /api/v1/members": (route) => {
      const body = route.request().postDataJSON();
      const member = { id: "m3", display_name: body.display_name, role: "observer", status: "active", project_ids: body.project_ids };
      state.members = [...state.members, member];
      return route.fulfill({ status: 201, json: { member } });
    },
    "POST /api/v1/members/m2/role": (route) => {
      state.members = [OWNER, { ...ANNA, project_ids: route.request().postDataJSON().project_ids }];
      return route.fulfill({ status: 204 });
    },
    "POST /api/v1/members/m2/revoke": (route) => {
      state.members = [OWNER, { ...ANNA, status: "revoked", project_ids: [] }];
      return route.fulfill({ status: 204 });
    },
    ...extra,
  };
  return { projects, routes };
}
const section = (page) => page.getByRole("region", { name: "Members" });
const row = (page, name) => section(page).getByRole("listitem").filter({ hasText: name });

test("the owner sees members with their role, status and projects", async ({ page }) => {
  await mockCore(page, workspace());
  await page.goto("/#access");
  await expect(row(page, "Olha Owner")).toContainText("Owner");
  await expect(row(page, "Olha Owner")).toContainText("All projects");
  await expect(row(page, "Anna")).toContainText("Observer");
  await expect(row(page, "Anna")).toContainText("Constant Learning");
  await expect(row(page, "Olha Owner").getByRole("button")).toHaveCount(0);
});

test("the owner adds an observer", async ({ page }) => {
  const core = await mockCore(page, workspace());
  await page.goto("/#access");
  await section(page).getByRole("button", { name: "Add observer" }).click();
  const dialog = page.getByRole("dialog", { name: "Add observer" });
  await dialog.getByLabel("Identity provider address (issuer)").fill("https://kc.example/realms/x");
  await dialog.getByLabel("User ID (subject)").fill("abc-123");
  await dialog.getByLabel("Name").fill("Bob");
  await dialog.getByLabel("Shop").check();
  await dialog.getByRole("button", { name: "Add observer" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(row(page, "Bob")).toContainText("Shop");
  expect(core.posts).toEqual([
    {
      path: "/api/v1/members",
      csrf: "csrf",
      body: { issuer: "https://kc.example/realms/x", subject: "abc-123", display_name: "Bob", role: "observer", project_ids: ["p2"] },
    },
  ]);
});

test("a refused observer keeps the dialog and says why", async ({ page }) => {
  await mockCore(
    page,
    workspace({
      "POST /api/v1/members": { status: 409, json: { error: { code: "member_exists", message: "member_exists" } } },
    }),
  );
  await page.goto("/#access");
  await section(page).getByRole("button", { name: "Add observer" }).click();
  const dialog = page.getByRole("dialog", { name: "Add observer" });
  await dialog.getByLabel("Identity provider address (issuer)").fill("https://kc.example/realms/x");
  await dialog.getByLabel("User ID (subject)").fill("abc-123");
  await dialog.getByLabel("Name").fill("Anna");
  await dialog.getByRole("button", { name: "Add observer" }).click();
  await expect(dialog.getByRole("alert")).toContainText("already registered");
});

test("the owner changes an observer's projects", async ({ page }) => {
  const core = await mockCore(page, workspace());
  await page.goto("/#access");
  await row(page, "Anna").getByRole("button", { name: "Change projects" }).click();
  const dialog = page.getByRole("dialog", { name: "Projects of Anna" });
  await expect(dialog.getByLabel("Constant Learning")).toBeChecked();
  await dialog.getByLabel("Constant Learning").uncheck();
  await dialog.getByLabel("Shop").check();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(row(page, "Anna")).toContainText("Shop");
  await expect(row(page, "Anna")).not.toContainText("Constant Learning");
  expect(core.posts[0].body).toEqual({ role: "observer", project_ids: ["p2"] });
});

test("an observer is revoked only after confirmation", async ({ page }) => {
  const core = await mockCore(page, workspace());
  await page.goto("/#access");
  await row(page, "Anna").getByRole("button", { name: "Revoke" }).click();
  const dialog = page.getByRole("dialog", { name: "Revoke Anna" });
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(core.posts).toEqual([]);
  await row(page, "Anna").getByRole("button", { name: "Revoke" }).click();
  await dialog.getByRole("button", { name: "Revoke access" }).click();
  await expect(row(page, "Anna")).toContainText("Revoked");
  await expect(row(page, "Anna").getByRole("button")).toHaveCount(0);
  expect(core.posts.map((p) => [p.path, p.csrf])).toEqual([["/api/v1/members/m2/revoke", "csrf"]]);
});

test("an observer gets no member list", async ({ page }) => {
  const session = { ...MEMBER, member: { id: "m2", display_name: "Anna", role: "observer" } };
  const core = await mockCore(page, { session, ...workspace() });
  await page.goto("/#access");
  await expect(page.getByRole("heading", { name: "Workspace permissions" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Members" })).toHaveCount(0);
  expect(core.requested).not.toContain("/api/v1/members");
});
