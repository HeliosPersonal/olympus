# Стан проєкту Olympus

Дата: 2026-12-28. Зріз: `main` на `c42f4c1`. Статуси окремих карток ведуть трекери пакетів і [task-inventory](task-inventory.md) (генерується, вручну не редагується).

## Коротко

- Зроблено 98 карток із 124. Без portfolio-expansion (release 2): 91 з 100.
- Локальний прототип клікається наскрізно: `tools/demo.sh`, сценарій у [demo.md](demo.md). Вільний ввід задач із тредом аналітика, кілька прогонів поспіль до «Deployed», відкат.
- Агенти, CI, GitHub, OIDC і деплой у прототипі **фейкові**. Наживо Olympus **не розгорнуто**.
- Наступна агентська картка: constant-learning-poc/T21; решта release 1 потребує власника.

## Картки по пакетах

| Пакет | Зроблено | Лишилося |
|---|---|---|
| platform-foundation | 10 / 10 | — |
| rust-architecture | 21 / 21 | — |
| ci-pipeline | 6 / 6 | — |
| rust-core | 16 / 16 | — |
| agent-delivery | 17 / 18 | T18 (власник, staging) |
| owner-channel | 7 / 8 | T8 (власник, production) |
| constant-learning-poc | 14 / 21 | T21, T12–T17 (власник) |
| portfolio-expansion | 7 / 24 | release 2, переважно планування |

## Що лишилося, за порядком

1. **Admission policy (constant-learning-poc/T19, done)**: проходить на kind v1.30.0 і v1.34.0, вимкнена за замовчуванням. T14 повторює прогін для кожної нової мінорної версії кластера.
2. **constant-learning-poc/T21**: окремий listener API для агентів.
3. **agent-delivery/T18**: довести ізоляцію агентів наживо.
4. **constant-learning-poc/T12**: увімкнути control plane (секрети в Infisical, `pod-max-pids` на наявному K3s, Keycloak, Cloudflare Access, GitHub App, `claude setup-token`).
5. **constant-learning-poc/T13, T14, T17, T15, T16** та **owner-channel/T8**.

## Перед увімкненням (T12)

Зауваження рев'ю T11 виправлені в [infrastructure-helios#63](https://github.com/HeliosPersonal/infrastructure-helios/pull/63). Лишилося зробити наживо:

- рішення власника 2026-12-28 (ARCH-29): агентські Jobs працюють у namespace `olympus-agents` на наявному вузлі K3s, окремого вузла немає; ризик виходу з контейнера на production прийнятий;
- спочатку зробити constant-learning-poc/T21 (окремий listener API для агентів), лише потім задати `olympus_trusted_proxy_cidrs` (pod /24 вузла з ingress-nginx);
- додати `--kubelet-arg=pod-max-pids=2048` на наявному K3s server (перезапуск K3s, потрібне вікно);
- перевірити, що обидва фіксовані ClusterIP вільні; потрібен Kubernetes 1.30+.

## Ніколи не перевірялося наживо

Виклики Claude, Kubernetes Jobs, GitHub App, читання з OpenObserve з боку Olympus, Telegram, докази релізу, backup і restore на production, будь-яке розгортання Olympus.
