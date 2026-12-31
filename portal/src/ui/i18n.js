const entries = `Аналіз|Analysis
Розробка|Development
UI-тести|UI tests
Бізнес-аналітик|Business analyst
Розробник|Developer
Тестувальник|Test engineer
Власник|Owner
Вручну|Manual
Потрібен фінальний production-гейт.|A final production gate is required.
Кожному блоку потрібна назва.|Every block needs a name.
Граф містить цикл або невідому залежність.|The graph has a cycle or a missing dependency.
Кожен блок має вести до Production.|Every block must lead to Production.
Запуск workflow v|Started workflow v
Очікує погодження production|Awaiting production approval
Початок спроби|Started attempt
Потрібне уточнення критеріїв від власника|Requested clarification from owner
Відновлено з|Resumed from
початку блоку|block entry
Власник погодив production · реліз перевірено|Owner approved production · release verified
Зупинка до виклику · вичерпано бюджет|Paused before invocation · budget exhausted
Критерії приймання та узгоджений обсяг|Acceptance criteria and agreed scope
Знімок робочої копії та diff|Working tree snapshot and diff
Звіт сценаріїв інтерфейсу|Interface test report
Висновок перевірки критеріїв|Acceptance review report
Результат rollout і smoke-тесту|Rollout and smoke test result
Результат блоку|Block result
Воркер перервано · checkpoint збережено|Worker interrupted · checkpoint saved
Oracle повернув зміни розробнику|Oracle requested developer rework
Артефакт збережено|Artifact saved
Розбіжності оцінок у Planning Poker|Planning Poker estimate variance
Фільтри історії чату|Chat history filters
Експорт результатів сесії|Export session results
Сповіщення про завершення раунду|Round completion notifications
Стани порожнього списку|Empty list states
Повторення складних слів|Review difficult words
Дашборд використання сховища|Storage utilization dashboard
Відповідь власника ·|Owner response ·
В роботі|In progress
Зупинено|Blocked
На погодженні|Awaiting approval
Завершено|Completed
Беклог|Backlog
У черзі|Queued
Виконується|Running
Збій|Failed
Потрібне уточнення|Needs clarification
Огляд|Overview
Проєкти|Projects
Дошка задач|Task board
Конструктор|Workflow builder
Агенти|Agents
Метрики|Metrics
Середовища|Environments
Обліковий запис|Account
Прийом задач|Task intake
Задачу не знайдено|Task not found
Тут поки немає задач.|No tasks here yet.
Твої проєкти від беклогу до production.|Your projects, from backlog to production.
Перевір логін і пароль.|Check your username and password.
Вхід до порталу|Welcome back
Демонстраційний вхід у Helios|Sign in to your Helios workspace
Логін|Username
Пароль|Password
Демоакаунт · demo / flux-demo|Demo accounts · demo or reader / flux-demo
Увійти|Sign in
РОБОЧИЙ ПРОСТІР|WORKSPACE
Проєкт|Project
ПЛАТФОРМА|PLATFORM
ОПЕРАЦІЇ|OPERATIONS
Локальне демо|Local demo
Вийти|Sign out
Центр керування|Control room
Нова задача|New task
Новий проєкт|New project
Розробка, агенти та релізи проєкту|Development, agents and releases for
Активні запуски|Active runs
в роботі|in progress
Потребують уваги|Needs attention
збої та погодження|failures and approvals
Витрати|Spend
за всі спроби|across all attempts
Задачі|Tasks
у цьому проєкті|in this project
Потік виконання|Execution flow
Деталі|Open task
Події запуску|Run events
блоків|blocks
Задачі проєкту|Project tasks
Дошка ↗|View board ↗
задач ·|tasks ·
Відкрити проєкт|Open project
Пошук|Search
Знайти задачу…|Find a task…
Статус|Status
Усі статуси|All statuses
Бюджет|Budget
Змінити ліміт|Edit limit
Запустити|Start run
Граф запуску|Run graph
Версія|Version
Призупинити симуляцію|Pause simulation
Автопрогін до staging|Run to staging
ІНСПЕКТОР БЛОКУ|BLOCK INSPECTOR
Спроба|Attempt
Завершити крок|Complete step
Симулювати збій|Simulate failure
Запитати уточнення|Request clarification
Повернути розробнику|Return to developer
Відновити спробу|Resume attempt
Погодити production|Approve production
Уточнення критеріїв|Clarification
Передати агенту|Send to agent
Артефакти та checkpoints|Artifacts and checkpoints
Вхідні артефакти:|Input artifacts:
опис задачі|task brief
Попередня версія:|Previous version:
Артефакти з’являться після виконання кроку.|Artifacts appear when this step runs.
МЕТРИКИ ЗАДАЧІ|TASK METRICS
токенів|tokens
с роботи|s of execution
Історія всіх спроб|Attempt history
Модель|Model
Інструкція|Instructions
Інструкція агента…|Agent instructions…
Вартість|Cost
демотариф|simulated pricing
Токени|Tokens
усі моделі|all models
Час агентів|Agent time
сума спроб|across attempts
Збої|Failures
за історію|all time
Використання за ролями|Usage by role
Деталізація за задачами|Task breakdown
Реліз погоджує власник|Owner approval required
Автоматичний допуск після Oracle|Automatic promotion after Oracle
Запуски середовища|Environment runs
Завершити сесію|End session
Потрібен додатний ліміт.|Enter a positive budget.
Назва вже існує.|This name already exists.
Ліміт задачі|Task budget
Закрити|Close
Бюджет, USD|Budget, USD
Назва|Title
Зберегти|Save
Ще немає виконаних спроб.|No recorded attempts yet.
ток.|tok.
Чернетка|Draft
UI-тестування|UI testing
Додати блок|Add block
Опубліковано для нових запусків|Published for new runs
Опублікувати|Publish
Опубліковано іншу ревізію профілю. Відкиньте чернетку і повторіть зміну.|Another profile revision was published. Discard the draft and repeat the change.
Для цієї ролі ще не опубліковано профіль.|No profile is published for this role yet.
Опубліковано іншу ревізію workflow. Відкрийте опубліковану версію і повторіть зміну.|Another workflow revision was published. Open the published version and repeat the change.
Конструктор потоку|Workflow canvas
Перевір залежності: усі блоки мають вести до Production без циклів.|Check dependencies. Every block must reach Production without a cycle.
Налаштування блоку|Block inspector
Блок|Block
Профіль агента|Agent profile
Модель цього блоку|Model override
З профілю ·|Inherit profile ·
Запуск після завершення блоків|Upstream dependencies
Видалити блок|Remove block
· Спроба|· Attempt
· Вхідні артефакти:|· Input artifacts:
с|s`
  .split("\n")
  .map((line) => line.split("|"));
const dict = new Map(entries);
let locale = localStorage.getItem("gf.locale") === "uk" ? "uk" : "en";
export const language = () => locale;
export function setLanguage(next) {
  locale = next;
  localStorage.setItem("gf.locale", next);
  document.documentElement.lang = next;
}
document.documentElement.lang = locale;
export const tr = (en, uk) => (locale === "uk" ? uk : en);
export function t(value) {
  if (typeof value !== "string") return value;
  if (value === "Inbox" && locale !== "uk") return "Decision inbox";
  if (locale === "uk")
    return (
      {
        "Audit trail": "Аудит подій",
        Monitoring: "Моніторинг",
        Inbox: "Вхідні рішення",
        "Cluster settings": "Налаштування кластера",
        "Task created": "Задачу створено",
        "Workflow published": "Workflow опубліковано",
        "Workspace owner": "Власник простору",
        "Workspace observer": "Спостерігач простору",
      }[value] || value
    );
  if (dict.has(value)) return dict.get(value);
  for (const [key, en] of entries) {
    if (
      value.startsWith(key + " ") ||
      (key.endsWith("v") && value.startsWith(key))
    )
      return (
        en +
        t(value.slice(key.length).trimStart()).replace(
          /^(.+)/,
          (_, s) => (key.endsWith("v") ? "" : " ") + s,
        )
      );
  }
  return value;
}
