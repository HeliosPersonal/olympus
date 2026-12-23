import { test, expect } from "@playwright/test";
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("gf.locale", "uk"));
  await page.goto("/");
  await page.getByRole("button", { name: "Увійти" }).click();
  await expect(
    page.getByRole("heading", { name: "Центр керування" }),
  ).toBeVisible();
});
test("Project navigation, custom workflow, new task and recovery after refresh", async ({
  page,
}) => {
  await page.getByRole("link", { name: "Конструктор" }).click();
  await page.getByRole("button", { name: "Додати блок" }).click();
  await page.getByLabel("Назва", { exact: true }).fill("Accessibility QA");
  await page.getByRole("button", { name: "Опублікувати" }).click();
  await expect(page.getByText("Опубліковано для нових запусків")).toBeVisible();
  await page.locator("aside").getByRole("link", { name: "Огляд" }).click();
  await page.getByRole("button", { name: "Нова задача" }).click();
  await page.getByLabel("Назва", { exact: true }).fill("Перевірка релізу");
  await page.getByLabel("Очікуваний результат").fill("Доступна картка");
  await page.getByLabel("Критерії приймання").fill("Картка відображається");
  await page.getByRole("button", { name: "Створити задачу" }).click();
  await page.getByRole("button", { name: "Запустити", exact: true }).click();
  await expect(
    page.getByRole("button", { name: /Accessibility QA/ }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Симулювати збій" }).click();
  // Reloading during the save would abort it: wait for the saved failure first.
  await expect(
    page.getByRole("button", { name: "Відновити спробу" }),
  ).toBeVisible();
  await page.reload();
  await page.getByRole("button", { name: "Відновити спробу" }).click();
  await page.getByRole("button", { name: "Автопрогін до staging" }).click();
  await page
    .getByRole("button", { name: "Погодити production" })
    .click({ timeout: 20000 });
  await expect(
    page.getByText("Власник погодив production · реліз перевірено"),
  ).toBeVisible();
});
test("All pages, project boundaries, sign out and denied login", async ({
  page,
}) => {
  for (const title of [
    "Проєкти",
    "Дошка задач",
    "Конструктор",
    "Агенти",
    "Метрики",
    "Середовища",
    "Доступ",
  ]) {
    await page
      .locator("aside")
      .getByRole("link", { name: new RegExp(title) })
      .click();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText(title);
  }
  await page.getByLabel("Проєкт", { exact: true }).selectOption("learning");
  await expect(page.getByText("Повторення складних слів")).toBeVisible();
  await expect(
    page.getByText("Розбіжності оцінок у Planning Poker"),
  ).toHaveCount(0);
  await page.getByTitle("Вийти").click();
  await page.getByLabel("Пароль").fill("wrong");
  await page.getByRole("button", { name: "Увійти" }).click();
  await expect(
    page.getByText("Перевір логін і пароль.", { exact: false }).last(),
  ).toBeVisible();
});
test("Oracle returns work while retaining completed test evidence", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Деталі", exact: true }).click();
  for (const node of ["Розробка", "UI-тести"]) {
    await page
      .getByRole("button", { name: new RegExp(node + " Виконується") })
      .click();
    await page.getByRole("button", { name: "Завершити крок" }).click();
    // The next action is only valid once this one has been saved and applied.
    await expect(
      page.getByRole("button", { name: node + " Завершено" }),
    ).toBeVisible();
  }
  await page.getByRole("button", { name: "Oracle Виконується" }).click();
  await page.getByRole("button", { name: "Повернути розробнику" }).click();
  await page.getByRole("button", { name: "Розробка Виконується" }).click();
  await expect(page.getByText("build-r1", { exact: true })).toBeVisible();
  await expect(
    page.getByRole("button", { name: "UI-тести Завершено" }),
  ).toBeVisible();
  await expect(
    page.getByText("Oracle повернув зміни розробнику"),
  ).toBeVisible();
});
// Holds every workspace save until release(), so a test can act while one is in flight.
async function holdSaves(page) {
  let release;
  const gate = new Promise((resolve) => (release = resolve));
  const saves = { held: 0, release };
  await page.route("**/api/workspace", async (route) => {
    if (route.request().method() === "POST") {
      saves.held++;
      await gate;
    }
    await route.continue();
  });
  return saves;
}
test("Step actions wait for an in-flight save instead of dropping the click", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Деталі", exact: true }).click();
  await page.getByRole("button", { name: "Розробка Виконується" }).click();
  const finish = page.getByRole("button", { name: "Завершити крок" });
  const saves = await holdSaves(page);
  await finish.click();
  await expect.poll(() => saves.held).toBe(1);

  await page.getByRole("button", { name: "UI-тести Виконується" }).click();
  await expect(
    page.getByRole("heading", { name: "UI-тести", exact: true }),
  ).toBeVisible();
  await expect(finish).toBeDisabled();
  await expect(
    page.getByRole("button", { name: "Симулювати збій" }),
  ).toBeDisabled();
  await expect(
    page.getByRole("button", { name: "Запитати уточнення" }),
  ).toBeDisabled();

  // Playwright holds this click back while the button is disabled. It proves that
  // a click requested during the save is delivered afterwards and takes effect.
  const second = finish.click({ timeout: 5000 });
  saves.release();
  await second;
  for (const node of ["Розробка", "UI-тести"])
    await expect(
      page.getByRole("button", { name: node + " Завершено" }),
    ).toBeVisible();
});
test("Reply form cannot be submitted while another save is in flight", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Деталі", exact: true }).click();
  await page.getByRole("button", { name: "Розробка Виконується" }).click();
  await page.getByRole("button", { name: "Запитати уточнення" }).click();
  const asking = page.getByRole("button", {
    name: "Розробка Потрібне уточнення",
  });
  await expect(asking).toBeVisible();

  const saves = await holdSaves(page);
  await page.getByRole("button", { name: "UI-тести Виконується" }).click();
  await page.getByRole("button", { name: "Завершити крок" }).click();
  await expect.poll(() => saves.held).toBe(1);

  await asking.click();
  await page.getByLabel("Уточнення критеріїв").fill("Лише основний сценарій");
  const submit = page.getByRole("button", { name: "Передати агенту" });
  await expect(submit).toBeDisabled();

  const reply = submit.click({ timeout: 5000 });
  saves.release();
  await reply;
  await expect(
    page.getByRole("button", { name: "Розробка Виконується" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "UI-тести Завершено" }),
  ).toBeVisible();
});
// The browser drops focus from a natively disabled button at its next rendering
// update, so let two frames pass before asserting where the focus is.
const nextFrames = (page) =>
  page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );
test("Keyboard activation of a step action keeps focus during the save", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Деталі", exact: true }).click();
  await page.getByRole("button", { name: "Розробка Виконується" }).click();
  const finish = page.getByRole("button", { name: "Завершити крок" });
  const saves = await holdSaves(page);
  await finish.press("Enter");
  await expect.poll(() => saves.held).toBe(1);

  await expect(finish).toBeDisabled();
  await nextFrames(page);
  await expect(finish).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Space");

  saves.release();
  await expect(
    page.getByRole("button", { name: "Розробка Завершено" }),
  ).toBeVisible();
  expect(saves.held).toBe(1);
});
test("Keyboard submission of a reply keeps focus during the save", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Деталі", exact: true }).click();
  await page.getByRole("button", { name: "Розробка Виконується" }).click();
  await page.getByRole("button", { name: "Запитати уточнення" }).click();
  await page.getByLabel("Уточнення критеріїв").fill("Лише основний сценарій");
  const submit = page.getByRole("button", { name: "Передати агенту" });
  const saves = await holdSaves(page);
  await submit.press("Enter");
  await expect.poll(() => saves.held).toBe(1);

  await expect(submit).toBeDisabled();
  await nextFrames(page);
  await expect(submit).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Space");

  saves.release();
  await expect(
    page.getByRole("button", { name: "Розробка Виконується" }),
  ).toBeVisible();
  expect(saves.held).toBe(1);
});
test("Mobile menu and workspace remain within viewport", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.locator("header .mobile").click();
  await page.getByRole("link", { name: "Метрики" }).click();
  await expect(
    page.getByRole("heading", { name: "Метрики", exact: true }),
  ).toBeVisible();
  expect(
    await page.evaluate(() => document.documentElement.scrollWidth),
  ).toBeLessThanOrEqual(390);
});
