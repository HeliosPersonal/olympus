# Стан проєкту Olympus

Дата: 2026-12-28. Зріз: `main` на `c42f4c1`. Статуси окремих карток ведуть трекери пакетів і [task-inventory](task-inventory.md) (генерується, вручну не редагується).

## Коротко

- Зроблено 96 карток із 122. Без portfolio-expansion (release 2): 89 з 98.
- Локальний прототип клікається наскрізно: `tools/demo.sh`, сценарій у [demo.md](demo.md). Вільний ввід задач із тредом аналітика, кілька прогонів поспіль до «Deployed», відкат.
- Агенти, CI, GitHub, OIDC і деплой у прототипі **фейкові**. Наживо Olympus **не розгорнуто**.
- Черга `task-route.js next` порожня: усе, що лишилося з release 1, потребує власника.

## Картки по пакетах

| Пакет | Зроблено | Лишилося |
|---|---|---|
| platform-foundation | 10 / 10 | — |
| rust-architecture | 21 / 21 | — |
| ci-pipeline | 6 / 6 | — |
| rust-core | 16 / 16 | — |
| agent-delivery | 17 / 18 | T18 (власник, staging) |
| owner-channel | 7 / 8 | T8 (власник, production) |
| constant-learning-poc | 12 / 19 | T19 blocked; T12–T17 (власник) |
| portfolio-expansion | 7 / 24 | release 2, переважно планування |

## Що лишилося, за порядком

1. **constant-learning-poc/T19**: policy в `infrastructure-helios` вимкнена за замовчуванням, статичні тести проходять. Кластерні тести не запускалися: потрібні `kind` і образ `kindest/node:v1.30.0` (дозвіл на завантаження), далі `DELIVERY_REQUIRE_KIND=1`. **Policy не вмикати:** списки полів складені для v1.30, а кластер за документацією k3s 1.34, де `PodSpec.resources` лишиться незахищеним (блокує T14).
2. **agent-delivery/T18**: довести ізоляцію агентів наживо.
3. **constant-learning-poc/T12**: увімкнути control plane (секрети в Infisical, вузол агентів, Keycloak, Cloudflare Access, GitHub App, `claude setup-token`).
4. **constant-learning-poc/T13, T14, T17, T15, T16** та **owner-channel/T8**.

## Перед увімкненням (з рев'ю T11)

- Політику агентського вузла обходить toleration `operator: Exists` без ключа або `spec.nodeName`.
- `10.42.0.0/16` як довірений проксі охоплює і pod-и агентів.
- `orchestrator-egress` дозволяє `olympus-api:8080`, а `api-ingress` оркестратор не пускає.
- Перевірити, що обидва фіксовані ClusterIP вільні; потрібен Kubernetes 1.30+.

## Ніколи не перевірялося наживо

Виклики Claude, Kubernetes Jobs, GitHub App, читання з OpenObserve з боку Olympus, Telegram, докази релізу, backup і restore на production, будь-яке розгортання Olympus.
