import { test, expect } from "@playwright/test";
test("The project metrics and task drill-down reconcile with recorded attempts", async ({
  page,
}) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await page
    .locator("aside")
    .getByRole("link", { name: "Metrics", exact: true })
    .click();
  await page.getByLabel("Reporting period").selectOption("0");
  const records = await page.evaluate(
    async () => (await (await fetch("/api/workspace")).json()).data.tasks,
  );
  const tasks = records.filter((t) => t.project === "overflow"),
    spent = tasks.flatMap((t) => t.log).reduce((s, e) => s + (e.cost || 0), 0);
  await expect(
    page.locator(".stat").filter({ hasText: "Execution cost" }),
  ).toContainText("$" + spent.toFixed(3));
  const detail = page.locator(".metric-table a").first(),
    href = await detail.getAttribute("href"),
    selected = tasks.find((t) => href.endsWith("/" + t.id));
  expect(selected).toBeTruthy();
  await detail.click();
  await expect(page).toHaveURL(new RegExp(selected.id));
});
