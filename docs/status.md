# Стан проєкту Olympus

Дата: 2026-12-28. Зріз: `main` на `c42f4c1`. Статуси окремих карток ведуть трекери пакетів і [task-inventory](task-inventory.md) (генерується, вручну не редагується).

## Коротко

- Зроблено 97 карток із 122. Без portfolio-expansion (release 2): 90 з 98.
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
| constant-learning-poc | 13 / 19 | T12–T17 (власник) |
| portfolio-expansion | 7 / 24 | release 2, переважно планування |

## Що лишилося, за порядком

1. **Admission policy (constant-learning-poc/T19, done)**: проходить на kind v1.30.0 і v1.34.0, вимкнена за замовчуванням. T14 повторює прогін для кожної нової мінорної версії кластера.
2. **agent-delivery/T18**: довести ізоляцію агентів наживо.
3. **constant-learning-poc/T12**: увімкнути control plane (секрети в Infisical, вузол агентів, Keycloak, Cloudflare Access, GitHub App, `claude setup-token`).
4. **constant-learning-poc/T13, T14, T17, T15, T16** та **owner-channel/T8**.

## Перед увімкненням (T12)

Зауваження рев'ю T11 виправлені в [infrastructure-helios#63](https://github.com/HeliosPersonal/infrastructure-helios/pull/63). Лишилося зробити наживо:

- задати `olympus_trusted_proxy_cidrs` (/24 вузла з ingress-nginx, не агентського) і закріпити ingress-nginx на цьому вузлі;
- перевірити живі pod-и поза `kube-system` і `monitoring` на toleration `Exists` без ключа та `nodeName`: політика їх відхилить (зокрема `kubectl debug node`);
- перевірити, що обидва фіксовані ClusterIP вільні; потрібен Kubernetes 1.30+.

## Ніколи не перевірялося наживо

Виклики Claude, Kubernetes Jobs, GitHub App, читання з OpenObserve з боку Olympus, Telegram, докази релізу, backup і restore на production, будь-яке розгортання Olympus.
