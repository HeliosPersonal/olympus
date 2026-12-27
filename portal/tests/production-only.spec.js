import { test, expect } from "@playwright/test";

test("Provisioning can create a production-only project with a manual release gate", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  const nav = page.locator("aside");
  await nav.getByRole("link", { name: "Projects", exact: true }).click();
  await page.getByRole("button", { name: "New project" }).click();
  await page.getByLabel("Title", { exact: true }).fill("Simple Service");
  await page.getByLabel("Project goal").fill("Publish a small service");
  await page.getByLabel("Deployment environments").selectOption("production");
  await expect(page.locator(".dialog pre")).toContainText("simple-service-production");
  await expect(page.locator(".dialog pre")).not.toContainText("simple-service-staging");
  await page.getByRole("button", { name: "Provision demo project" }).click();

  await nav.getByRole("link", { name: "Environments", exact: true }).click();
  const environments = page.getByRole("navigation", { name: "Deployment environments" });
  await expect(environments.getByRole("link", { name: "Production" })).toBeVisible();
  await expect(environments.getByRole("link", { name: "Staging" })).toHaveCount(0);
  await expect(page.getByText("simple-service-production", { exact: true })).toBeVisible();

  const project = await page.evaluate(async () =>
    (await (await fetch("/api/workspace")).json()).data.projects.find(item => item.id === "simple-service")
  );
  expect(project.targets).toEqual({ production: "simple-service-production" });
  expect(project.graph.find(node => node.id === "prod")).toMatchObject({ agent: "human", deps: ["review"] });
});

test("Project environment settings can keep production available and run only staging and preview", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await page.locator("aside").getByRole("link", { name: "Environments", exact: true }).click();
  await page.getByRole("button", { name: "Environment settings", exact: true }).click();
  await page.locator(".deployment-target-row").filter({hasText: "Production"}).getByRole("checkbox").uncheck();
  await page.getByLabel("New environment slug").fill("preview");
  await page.getByRole("button", { name: "Add environment", exact: true }).click();
  await page.locator(".deployment-target-row").filter({hasText: "preview"}).getByRole("checkbox").check();
  await page.getByRole("button", { name: "Move up: preview" }).click();
  await page.getByRole("button", { name: "Save deployment settings" }).click();
  await page.getByRole("navigation", {name:"Deployment environments"}).getByRole("link", {name:"preview",exact:true}).click();
  await expect(page.getByText("overflow-preview", {exact:true})).toBeVisible();
  const project = await page.evaluate(async () => (await (await fetch("/api/workspace")).json()).data.projects[0]);
  expect(project.deploymentOrder).toEqual(["preview","staging"]);
  expect(project.targets.production).toBe("apps-production");
  expect(project.graph.some(n=>n.id==="prod")).toBe(false);
  await page.reload();
  await expect(page.getByText("overflow-preview", {exact:true})).toBeVisible();
});

test("Long deployment names and Ukrainian target details fit at narrow widths", async ({ page }) => {
  const slug = "x".repeat(63);
  await page.goto("/");
  await page.locator(".login .lang select").selectOption("uk");
  await page.getByRole("button", { name: "Увійти", exact: true }).click();
  await page.locator("aside").getByRole("link", { name: "Середовища", exact: true }).click();
  await page.getByRole("button", { name: "Налаштування середовищ", exact: true }).click();
  await page.getByLabel("Назва нового середовища").fill(slug);
  await page.getByRole("button", { name: "Додати середовище", exact: true }).click();
  await page.getByRole("button", { name: "Зберегти налаштування розгортання" }).click();
  const environment = page.getByRole("navigation", { name: "Середовища розгортання" })
    .getByRole("link", { name: slug, exact: true });
  await expect(environment).toBeVisible();

  for (const width of [801, 320]) {
    await page.setViewportSize({ width, height: 800 });
    await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
    for (const detail of await page.locator(".target-info dd").all()) {
      expect((await detail.boundingBox())?.width).toBeGreaterThan(70);
    }
    const name = page.locator(".deployment-target-row > b").filter({ hasText: slug });
    expect(await name.evaluate((element) => element.scrollWidth <= element.clientWidth + 1)).toBe(true);
    expect(await environment.evaluate((element) => element.getBoundingClientRect().right <= innerWidth)).toBe(true);
  }
});
