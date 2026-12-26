# Стан проєкту Olympus

Дата: 2026-12-26. Зріз: `main` на `dd1cfc2`. Це єдине місце зі станом проєкту. Статуси окремих карток ведуть трекери пакетів і [task-inventory](task-inventory.md) (генерується, вручну не редагується).

## Коротко

- Зроблено 83 картки зі 107. Без portfolio-expansion (release 2): 83 з 92, тобто близько 90 % за кількістю карток. Це не 90 % часу чи ризику: майже все, що лишилося, це живе середовище.
- Ядро release 1 написане й перевірене **лише на фікстурах** (тимчасовий PostgreSQL, фейкові GitHub, Kubernetes, OIDC, Bot API, агенти).
- **Жоден агент поки не може працювати наживо**: частини виконання не підключені в бінарниках.
- З Olympus **нічого не розгорнуто** на Helios. Образи публікуються в GHCR, `deploy/release/deployed.json` порожній. Перехід на OpenObserve (platform-foundation) виконано наживо.
- Наступна картка: agent-delivery/T14.

## Картки по пакетах

| Пакет | Зроблено | Лишилося |
|---|---|---|
| [platform-foundation](features/platform-foundation/tasks/tracker.md) | 10 / 10 | — |
| [rust-architecture](features/rust-architecture/tasks/tracker.md) | 21 / 21 | — |
| [ci-pipeline](features/ci-pipeline/tasks/tracker.md) | 6 / 6 | — |
| [rust-core](features/rust-core/tasks/tracker.md) | 16 / 16 | — |
| [agent-delivery](features/agent-delivery/tasks/tracker.md) | 13 / 14 | T14 |
| [owner-channel](features/owner-channel/tasks/tracker.md) | 7 / 8 | T8 |
| [constant-learning-poc](features/constant-learning-poc/tasks/tracker.md) | 10 / 17 | T11–T17 |
| [portfolio-expansion](features/portfolio-expansion/tasks/tracker.md) | 0 / 15 | release 2, лише планування |
| **Разом** | **83 / 107** | **24** |

## Що працює (на фікстурах)

- API та оркестратор на PostgreSQL: черга кроків, fenced leases, таймери, сигнали, артефакти, задачі, граф прогону, вартість, вхід через OIDC.
- Незалежні Developer і QA з фейковими агентами, перевірка точної пари комітів, повернення на доробку, квоти й облік.
- Злиття перевіреного PR, докази кандидата, погодження саме цього кандидата, один dispatch релізу, спостереження після релізу, пропозиція rollback.
- Telegram-бот проти фейкового Bot API, inbox рішень.
- Повний цикл із закритим браузером ([PR #158](https://github.com/HeliosPersonal/olympus/pull/158)).
- В оркестраторі вже підключені dispatcher релізу, спостереження та maintenance.

## Є в коді, але НЕ підключено

Закриває це все agent-delivery/T14. Картка велика, її варто розділити.

- Виконавець кроків в оркестраторі — лише `fixture` (для розробки) або `UnconfiguredExecutor`, який завалює кожен крок.
- Без виклику з бінарників: `DeliveryExecutor` / `DeliveryPorts`, `JobCheckRunner`, `JobReaper`, `ToolWorker`, `PullRequestReconciler`, `RepositoryMirror::fetch`, `protect_path`.
- `olympus-admin` не має команд для execution grant, профілів ролей, egress allowlist і перемикача автозлиття.
- API не віддає статичні файли порталу, образу порталу немає.
- UI запускає прогони на вигаданій ревізії (`FIXTURE_SOURCE_REVISION`).

## Ніколи не перевірялося наживо

Виклики Claude, Kubernetes Jobs, GitHub App (webhooks, merge, dispatch), читання з OpenObserve з боку Olympus, Telegram, надсилання доказів релізу, backup і restore, будь-яке розгортання Olympus.

## Відкриті картки

| Картка | Хто | Що потрібно від власника |
|---|---|---|
| [agent-delivery/T14](features/agent-delivery/tasks/t14.md) — зібрати runtime | агент (fixture) | змержити, якщо зміни зачеплять захищені шляхи |
| [constant-learning-poc/T11](features/constant-learning-poc/tasks/t11.md) — маніфести Helios | агент (fixture, репозиторій helios) | рев'ю та merge Terraform |
| [constant-learning-poc/T12](features/constant-learning-poc/tasks/t12.md) — увімкнути control plane | власник + оператор | проєкт `olympus` в Infisical і значення секретів (список у картці), вузол для агентів, клієнт Keycloak, Cloudflare Access, GitHub App і rulesets, `claude setup-token`, `CL_RELEASE_KUBECONFIG`, погодження кожного кроку |
| [constant-learning-poc/T13](features/constant-learning-poc/tasks/t13.md) — закрити старі шляхи в production | власник | погодження, застосування `legacy-shutdown.patch`, нова Infisical identity та ротація |
| [constant-learning-poc/T14](features/constant-learning-poc/tasks/t14.md) — перевірити ізоляцію | власник + незалежний рев'юер | go/no-go, перевірки на кластері |
| [constant-learning-poc/T17](features/constant-learning-poc/tasks/t17.md) — перший живий агент | власник | вибрати маленьку задачу, змержити перший PR |
| [owner-channel/T8](features/owner-channel/tasks/t8.md) — увімкнути бота | власник | бот у BotFather, токен в Infisical, прив'язка |
| [constant-learning-poc/T15](features/constant-learning-poc/tasks/t15.md) — реліз погодженого digest | власник | окреме погодження production |
| [constant-learning-poc/T16](features/constant-learning-poc/tasks/t16.md) — короткий звіт | агент (metadata) | нічого, лише після T15 і owner-channel/T8 |

Усі відкриті картки мають `ready: false`: перед стартом їх треба переписати за розділом «Re-preparation» і пройти аудит готовності.

## Критичний шлях до першого живого релізу

1. agent-delivery/T14.
2. constant-learning-poc/T11 → T12 → T13 → T14.
3. constant-learning-poc/T17 (перший кандидат від справжніх агентів).
4. constant-learning-poc/T15 (реліз), потім owner-channel/T8 і constant-learning-poc/T16. T8 можна зробити паралельно з T15.

Паралельно, **жодна картка цього повністю не веде**:

- **Ізоляція release identity Constant Learning (ARCH-13).** `patch` на Deployment дозволяє змонтувати будь-який Secret простору `apps-production`, увімкнути `privileged`, `hostPath` чи будь-який service account. Потрібен примусовий Pod Security або admission control, за потреби ще й окремий namespace. Картки T12 і T14 це вимагають як умову go, але жодна картка цього не будує. **Потрібна нова картка.**
- **Підготовка репозиторію `constant-learning` до першої перевірки в Job (до T17):** два тести, яким потрібен PostgreSQL, позначити `[DockerFact]`; створити проєкт `tests/acceptance/`.
- **Доступ кластера до GHCR** для образу `olympus-agent-dotnet`.
- Середовище `candidate` і змінна `OLYMPUS_EVIDENCE_URL` у `constant-learning` відсутні (є в обсязі T12). `candidate-build.yml` ще жодного разу не запускався.
- Модуль release identity (`infrastructure-helios/deploy/olympus/identity`) не підключений у `terraform/`, секрету `CL_RELEASE_KUBECONFIG` немає (обсяг T12).

## Ризики за важливістю

**Критичні (до першого живого Job або релізу)**

- ARCH-13, описано вище.
- Команди тестів працюють під тим самим користувачем, що й CLI агента, і можуть прочитати токен провайдера.
- Код кандидата може підробити власний TRX-звіт або підмінити тести QA з тими самими назвами. Разом з автозлиттям це обхід перевірки.
- Старий `ci-cd.yml` у `constant-learning` досі запускає production-деплой на кожен push у `main`. Стримує його лише обов'язкове погодження середовища `production` (до T13).

**Високі**

- Інтеграції ніколи не працювали наживо: перші помилки проявляться вже в production-оточенні.
- Читання bundle агента без обмеження розміру (пам'ять оркестратора).
- `main` репозиторію `olympus` не захищений (свідоме рішення ARCH-36).

**Середні (відкладені зауваження рев'ю)**

- Тимчасова помилка сховища в legacy-шляху «спалює» погодження (відмова в безпечний бік).
- Для доказів релізу порядок надходження важливіший за номер спроби.
- Пізній звіт старого релізу витісняє новіше вікно спостереження.
- Відкрита incident-задача придушує наступні, доки її не скасовано.
- Job CI «Test with PostgreSQL and Azurite» триває близько 22 хв із ліміту 45 хв, переважно через тест .NET-образу.
- CI не запускає Playwright-тести порталу проти Rust API (`e2e:rust`, `e2e:agent`).

## Потрібні рішення власника

1. Як закривати ARCH-13 (admission control / Pod Security, чи також окремий namespace) і чи створити картку зараз.
2. Чи ділити agent-delivery/T14 на кілька карток.
3. Розмір вузла для агентів і квоту pod-ів.
4. Який digest записати як відомо справний перед першою пропозицією rollback.
5. Яку маленьку задачу віддати першим живим агентам (T17).

## Відкриті Dependabot PR

| PR | Оновлення | Перевірки |
|---|---|---|
| [#133](https://github.com/HeliosPersonal/olympus/pull/133) | postgres 18.6 → 18.7 | без помилок |
| [#134](https://github.com/HeliosPersonal/olympus/pull/134) | taiki-e/install-action | падає «Test with PostgreSQL and Azurite» |
| [#135](https://github.com/HeliosPersonal/olympus/pull/135) | tokio 1.55 | без помилок |
| [#136](https://github.com/HeliosPersonal/olympus/pull/136) | jsonschema 0.24 | падає політика залежностей (ліцензія, див. коментар у `Cargo.toml`) |
| [#137](https://github.com/HeliosPersonal/olympus/pull/137) | rand 0.10 | падають clippy, build, тести |
| [#138](https://github.com/HeliosPersonal/olympus/pull/138) | пакети порталу | без помилок |
