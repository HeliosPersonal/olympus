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
    "Обліковий запис",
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
// Every other control that saves: a click during another save must wait, not vanish.
const WAIT = { timeout: 5000 };
const visit = (page, hash) =>
  page.evaluate((value) => (location.hash = value), hash);
const button = (page, name) =>
  page.getByRole("button", { name, exact: true });
const saveConnection = async (page) => {
  await visit(page, "cluster");
  await button(page, "Зберегти").click(WAIT);
};
const toggleTriage = async (page) => {
  await visit(page, "monitor");
  await page.getByLabel("Автоаналіз повторних інцидентів").click(WAIT);
};
async function fillTask(page, title) {
  await visit(page, "overview");
  await button(page, "Нова задача").click(WAIT);
  await page.getByLabel("Назва", { exact: true }).fill(title, WAIT);
  await page.getByLabel("Очікуваний результат").fill("Картка", WAIT);
  await page.getByLabel("Критерії приймання").fill("Її видно", WAIT);
}
const workspace = (page) =>
  page.evaluate(async () => (await (await fetch("/api/workspace")).json()).data);
const savingControls = [
  {
    name: "Start task",
    async setup(page) {
      await fillTask(page, "Чекає запуску");
      await button(page, "Створити задачу").click(WAIT);
      await expect(button(page, "Запустити")).toBeVisible();
      return page.evaluate(() => location.hash);
    },
    async open(page, hash) {
      await visit(page, hash);
      return button(page, "Запустити");
    },
    done: (page) => expect(button(page, "Запустити")).toHaveCount(0),
  },
  {
    name: "Publish workflow",
    async open(page) {
      await visit(page, "builder");
      return button(page, "Опублікувати");
    },
    done: (page) =>
      expect(page.getByText("Опубліковано для нових запусків")).toBeVisible(),
  },
  {
    name: "Save agent profile",
    async open(page) {
      await visit(page, "agents");
      await page.getByLabel("Інструкція").fill("Перевіряй межі", WAIT);
      return button(page, "Зберегти профіль");
    },
    done: (page) =>
      expect(page.getByText("Збережено для нових запусків")).toBeVisible(),
  },
  {
    name: "Create task",
    async open(page) {
      await fillTask(page, "Не загубити задачу");
      return button(page, "Створити задачу");
    },
    done: (page) =>
      expect(
        page.getByRole("heading", { name: "Не загубити задачу", level: 1 }),
      ).toBeVisible(),
  },
  {
    name: "Provision project",
    async open(page) {
      await visit(page, "projects");
      await button(page, "Новий проєкт").click(WAIT);
      await page.getByLabel("Назва", { exact: true }).fill("Held project", WAIT);
      await page.getByLabel("Ціль проєкту").fill("Перевірка", WAIT);
      return button(page, "Створити демопроєкт");
    },
    done: (page) =>
      expect(page.getByLabel("Проєкт", { exact: true })).toHaveValue(
        "held-project",
      ),
  },
  {
    name: "Save task budget",
    async setup(page) {
      await button(page, "Деталі").click(WAIT);
      await expect(button(page, "Змінити ліміт")).toBeVisible();
      return page.evaluate(() => location.hash);
    },
    async open(page, hash) {
      await visit(page, hash);
      await button(page, "Змінити ліміт").click(WAIT);
      await page.getByLabel("Бюджет, USD").fill("7", WAIT);
      return button(page, "Зберегти");
    },
    done: (page) => expect(page.getByText("Бюджет $7.000")).toBeVisible(),
  },
  {
    name: "Toggle automatic triage",
    first: saveConnection,
    async open(page) {
      await visit(page, "monitor");
      return page.getByLabel("Автоаналіз повторних інцидентів");
    },
    done: (page) =>
      expect(
        page.getByLabel("Автоаналіз повторних інцидентів"),
      ).not.toBeChecked(),
  },
  {
    name: "Triage incident",
    async open(page) {
      await visit(page, "monitor");
      await page.locator('a.row[href^="#monitor/"]').first().click(WAIT);
      return button(page, "Аналізувати виняток");
    },
    done: (page) =>
      expect(button(page, "Перевірити гіпотезу")).toBeVisible(),
  },
  {
    name: "Save cluster connection",
    async open(page) {
      await visit(page, "cluster");
      await page.getByLabel("Увімкнено").uncheck(WAIT);
      return button(page, "Зберегти");
    },
    done: (page) =>
      expect(
        page.getByText("Integration configured · Kubernetes"),
      ).toBeVisible(),
  },
  {
    name: "Run cluster inspection",
    async open(page) {
      await visit(page, "env");
      return button(page, "Запустити перевірку");
    },
    done: (page) => expect(page.getByText(/^Job /)).toBeVisible(),
  },
  {
    name: "Save deployment settings",
    async open(page) {
      await visit(page, "env");
      await button(page, "Налаштування середовищ").click(WAIT);
      return button(page, "Зберегти налаштування розгортання");
    },
    done: (page) =>
      expect
        .poll(
          async () => (await workspace(page)).projects[0].deploymentOrder,
          WAIT,
        )
        .toBeTruthy(),
  },
];
for (const { name, setup, first = toggleTriage, open, done } of savingControls)
  test(name + " waits for an in-flight save", async ({ page }) => {
    const prepared = await setup?.(page);
    const saves = await holdSaves(page);
    await first(page);
    await expect.poll(() => saves.held, WAIT).toBe(1);

    const control = await open(page, prepared);
    await expect(control).toHaveAttribute("aria-disabled", "true");
    await control.focus(WAIT);
    await expect(control).toBeFocused();

    const click = control.click(WAIT);
    saves.release();
    await click;
    await done(page);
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
