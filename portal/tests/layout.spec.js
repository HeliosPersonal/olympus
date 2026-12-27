import { expect, test } from "@playwright/test";

test("search controls and tall dialogs stay usable on a short phone screen", async ({
  page,
}) => {
  const viewport = { width: 320, height: 480 };
  await page.setViewportSize(viewport);
  await page.addInitScript(() => localStorage.setItem("gf.locale", "uk"));
  await page.goto("/");
  await page.getByRole("button", { name: "Увійти" }).click();

  await page.getByRole("button", { name: "Перемкнути задачу" }).click();
  const switcher = page.getByRole("dialog", { name: "Перемкнути задачу" });
  const search = switcher.getByRole("textbox", { name: "Пошук у проєктах" });
  await expect(search).toBeFocused();
  const searchBounds = await search.boundingBox();
  const switcherBounds = await switcher.boundingBox();
  expect(searchBounds.x + searchBounds.width).toBeLessThan(
    switcherBounds.x + switcherBounds.width,
  );
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "Меню", exact: true }).click();
  await page.locator("aside").getByRole("link", { name: "Проєкти" }).click();
  await page.getByRole("button", { name: "Новий проєкт" }).click();
  const form = page.locator("form.provision-dialog");
  await form.getByLabel("Назва", { exact: true }).fill("Responsive project");
  await form.getByLabel("Назва репозиторію").fill("a".repeat(52));

  const formBounds = await form.boundingBox();
  expect(formBounds.y).toBeGreaterThanOrEqual(0);
  expect(formBounds.y + formBounds.height).toBeLessThanOrEqual(viewport.height);
  const submit = form.getByRole("button", { name: "Створити демопроєкт" });
  await submit.scrollIntoViewIfNeeded();
  await expect(submit).toBeInViewport({ ratio: 1 });
  await expect(form.getByRole("button", { name: "Закрити" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(
    viewport.width,
  );
});
