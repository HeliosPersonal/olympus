// Cluster settings on the core: the state of each integration and what the owner must do.
import React from "react";
import { Network } from "lucide-react";
import { tr } from "../i18n.js";
import "../../styles/cluster-status.css";

const STATES = {
  configured: ["Configured", "Налаштовано", "done"],
  not_configured: ["Not configured", "Не налаштовано", "blocked"],
  disabled: ["Disabled", "Вимкнено", "waiting"],
};

/** What the owner does next, per state. */
const CARDS = {
  github: {
    title: "GitHub",
    configured: ["Webhooks and CI results can reach Olympus. The GitHub App that delivers changes is set on the orchestrator, which this screen does not check.", "Webhook-и та результати CI можуть надходити в Olympus. GitHub App, який доставляє зміни, налаштовується на оркестраторі — цей екран його не перевіряє."],
    not_configured: ["Set OLYMPUS_GITHUB_WEBHOOK_SECRET or OLYMPUS_GITHUB_PINS on the API.", "Задай OLYMPUS_GITHUB_WEBHOOK_SECRET або OLYMPUS_GITHUB_PINS для API."],
  },
  kubernetes: {
    title: "Kubernetes",
    disabled: ["The API has no cluster access. Nothing to set up until cluster inspection is delivered (T21).", "API не має доступу до кластера. Нічого налаштовувати, доки не зʼявиться перевірка кластера (T21)."],
  },
  infisical: {
    title: "Infisical",
    disabled: ["Olympus does not connect to Infisical. Manage secrets in Infisical itself.", "Olympus не підключається до Infisical. Керуй секретами в самому Infisical."],
  },
  telemetry: {
    title: "OpenTelemetry",
    configured: ["The API exports traces and metrics. Delivery to the collector is not checked here.", "API експортує трейси та метрики. Доставку до колектора тут не перевіряють."],
    not_configured: ["Set OTEL_EXPORTER_OTLP_ENDPOINT on the API.", "Задай OTEL_EXPORTER_OTLP_ENDPOINT для API."],
    disabled: ["Export is switched off by OTEL_SDK_DISABLED. Remove it to export again.", "Експорт вимкнено змінною OTEL_SDK_DISABLED. Прибери її, щоб увімкнути знову."],
  },
  telegram: {
    title: "Telegram",
    configured: ["The API accepts the Telegram gateway. Link your account on the Telegram screen.", "API приймає Telegram-шлюз. Привʼяжи свій акаунт на екрані Telegram."],
    not_configured: ["Create a bot, then set OLYMPUS_TELEGRAM_BOT_USERNAME and OLYMPUS_OWNER_CHANNEL_KEY on the API and start the gateway.", "Створи бота, задай OLYMPUS_TELEGRAM_BOT_USERNAME і OLYMPUS_OWNER_CHANNEL_KEY для API та запусти шлюз."],
  },
  agents: {
    title: ["Agents", "Агенти"],
    configured: ["The API accepts agent jobs. Whether runs use agents is decided by the orchestrator, which this screen does not check.", "API приймає завдання агентів. Чи використовують запуски агентів, вирішує оркестратор — цей екран його не перевіряє."],
    not_configured: ["Set OLYMPUS_AGENT_TOKEN_KEY and OLYMPUS_AGENT_API_BIND on the API.", "Задай OLYMPUS_AGENT_TOKEN_KEY і OLYMPUS_AGENT_API_BIND для API."],
  },
};
// The demo's four connections, then the services of Olympus itself.
const SECTIONS = [
  ["shared-connections", ["Shared connections", "Спільні підключення"], ["kubernetes", "infisical", "github", "telemetry"]],
  ["olympus-services", ["Olympus services", "Сервіси Olympus"], ["telegram", "agents"]],
];

export function ClusterStatus({ db }) {
  if (db.integrations === null) {
    return (
      <section className="pad" role="note">
        <h2>{tr("Status unavailable", "Стан недоступний")}</h2>
        <p>
          {tr(
            "This server does not answer integration status. Update the API and route /api/v1/integrations to it.",
            "Цей сервер не повертає стан інтеграцій. Онови API та спрямуй на нього /api/v1/integrations.",
          )}
        </p>
      </section>
    );
  }
  if (!db.integrations) {
    // A failed first read is the shell's alert.
    return db.errors?.cluster ? null : (
      <p className="empty">{tr("Loading integrations…", "Завантаження інтеграцій…")}</p>
    );
  }
  const states = new Map(db.integrations.map((item) => [item.name, item.state]));
  return (
    <>
      <p>
        {tr(
          "Shared connections for all Helios projects. They are configured on the server; this screen shows only whether their settings are present, never the values.",
          "Спільні підключення для всіх проєктів Helios. Їх налаштовують на сервері; тут видно лише, чи задані налаштування, але не їхні значення.",
        )}
      </p>
      {SECTIONS.map(([id, heading, names]) => (
        <div key={id} role="region" aria-labelledby={id}>
          <h2 id={id} className="integration-heading">
            {tr(...heading)}
          </h2>
          <div className="integration-grid">
            {names
              .filter((name) => states.has(name))
              .map((name) => {
                const card = CARDS[name];
                const state = states.get(name);
                const [en, uk, tone] = STATES[state] ?? [state, state, "waiting"];
                return (
                  <article className="pad" key={name}>
                    <Network aria-hidden="true" />
                    <h3>{Array.isArray(card.title) ? tr(...card.title) : card.title}</h3>
                    <span className={"tag " + tone}>
                      <i />
                      {tr(en, uk)}
                    </span>
                    {card[state] && <p>{tr(...card[state])}</p>}
                  </article>
                );
              })}
          </div>
        </div>
      ))}
    </>
  );
}
