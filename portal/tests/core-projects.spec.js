import { test, expect } from "@playwright/test";
import { mockCore, task, MEMBER, PROJECTS } from "./core-mock.js";

// Adding and switching projects in the production portal (project `prototype`).
const NEW = { id: "p2", slug: "billing-api", name: "Billing API" };
const sidebar = (page) => page.locator("aside");
const switcher = (page) => sidebar(page).getByRole("combobox", { name: "Project" });

/** A mocked core whose project list grows with each accepted POST. */
async function withProjects(page, { answer, list = PROJECTS, session, tasks = [] } = {}) {
  const projects = list.map((p) => ({ repository: null, ...p }));
  const core = await mockCore(page, {
    session,
    tasks,
    routes: {
      "GET /api/v1/projects": (route) => route.fulfill({ json: { projects } }),
      "POST /api/v1/projects": (route) => {
        if (answer) return route.fulfill(answer);
        const { slug, name } = route.request().postDataJSON();
        projects.push({ id: NEW.id, slug, name, repository: null });
        return route.fulfill({ status: 201, json: { project: { id: NEW.id, slug, name } } });
      },
    },
  });
  return core;
}
const openDialog = async (page) => {
  await page.goto("/#projects");
  await page.getByRole("button", { name: "New project" }).click();
  return page.locator(".provision-dialog");
};

test("the dialog asks for name and slug only and says what is not provisioned", async ({ page }) => {
  await withProjects(page);
  const dialog = await openDialog(page);
  await expect(dialog).toContainText("Repository, secrets and namespaces are not provisioned from the portal yet");
  await expect(dialog.locator("input")).toHaveCount(2);
  await expect(dialog.locator("textarea, select, pre")).toHaveCount(0);
  await expect(dialog).not.toContainText(/demo/i);
});

test("a new project is selected and appears in the switcher and catalogue", async ({ page }) => {
  const core = await withProjects(page, { tasks: [task(1, { title: "Old project work" })] });
  const dialog = await openDialog(page);
  await dialog.getByLabel("Name").fill("Billing API");
  await expect(dialog.getByLabel("Slug")).toHaveValue("billing-api");
  await dialog.getByRole("button", { name: "Add project" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(switcher(page)).toHaveValue(NEW.id);
  await expect(switcher(page).locator("option")).toHaveText(["Constant Learning", "Billing API"]);
  expect(core.posts).toEqual([
    { path: "/api/v1/projects", csrf: "csrf", body: { slug: "billing-api", name: "Billing API" } },
  ]);
  await sidebar(page).getByRole("link", { name: "Projects" }).click();
  await expect(page.locator(".project-catalog section")).toHaveCount(2);
  await expect(page.locator(".project-catalog")).toContainText("Billing API");
  await page.reload();
  await expect(switcher(page)).toHaveValue(NEW.id);
});

test("the first project can be added to an empty portal", async ({ page }) => {
  await withProjects(page, { list: [] });
  const dialog = await openDialog(page);
  await dialog.getByLabel("Name").fill("Billing API");
  await dialog.getByRole("button", { name: "Add project" }).click();
  await expect(switcher(page)).toHaveValue(NEW.id);
});

for (const [status, code, message] of [
  [409, "project_exists", "A project with this slug already exists"],
  [422, "invalid_request", "The core refused the name or slug"],
]) {
  test(`a ${status} answer is shown in the dialog, which stays open`, async ({ page }) => {
    await withProjects(page, { answer: { status, json: { error: { code, message: code } } } });
    const dialog = await openDialog(page);
    await dialog.getByLabel("Name").fill("Billing API");
    await dialog.getByRole("button", { name: "Add project" }).click();
    await expect(dialog.getByRole("alert")).toContainText(message);
    await expect(dialog.getByLabel("Name")).toHaveValue("Billing API");
    await expect(switcher(page).locator("option")).toHaveCount(1);
  });
}

test("a slug the core would refuse is not sent", async ({ page }) => {
  const core = await withProjects(page);
  const dialog = await openDialog(page);
  await dialog.getByLabel("Name").fill("Billing API");
  await dialog.getByLabel("Slug").fill("-Bad Slug");
  await dialog.getByRole("button", { name: "Add project" }).click();
  await expect(dialog).toBeVisible();
  expect(core.posts).toEqual([]);
});

test("the catalogue shows a bound repository and switches the project", async ({ page }) => {
  await withProjects(page, {
    list: [...PROJECTS, { ...NEW, repository: "acme/billing" }],
    tasks: [task(2, { title: "Bill the customer", project_id: NEW.id })],
  });
  await page.goto("/#projects");
  const card = page.locator(".project-catalog section").filter({ hasText: "Billing API" });
  await expect(card).toContainText("acme/billing");
  await expect(card).not.toContainText("Repository paths");
  await card.getByRole("button", { name: /Open project/ }).click();
  await expect(switcher(page)).toHaveValue(NEW.id);
  await sidebar(page).getByRole("link", { name: /^Task board/ }).click();
  await expect(page.locator(".board")).toContainText("Bill the customer");
});

test("an observer cannot add a project", async ({ page }) => {
  await withProjects(page, { session: { ...MEMBER, member: { ...MEMBER.member, role: "observer" } } });
  await page.goto("/#projects");
  await expect(page.locator(".project-catalog")).toContainText("Constant Learning");
  await expect(page.getByRole("button", { name: "New project" })).toHaveCount(0);
});
