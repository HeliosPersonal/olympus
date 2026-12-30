import React, { useState } from "react";
import { Network } from "lucide-react";
import { t, tr, language } from "../i18n.js";
import { integrations } from "../panels.jsx";
import { api } from "../../data/demo/api.js";
import { integrationDefaults } from "../../operations/operations-data.js";
import { ClusterStatus } from "./cluster-status.jsx";
export function Cluster({ source, ...props }) {
  return source?.kind === "core" ? <ClusterStatus {...props} /> : <DemoCluster {...props} />;
}
function DemoCluster({ db, admin, change, busy }) {
  const [service, S] = useState("Kubernetes");
  const [probe, setProbe] = useState("");
  const probeLabels = {
    pending: tr("Checking identity…", "Перевіряємо ідентичність…"),
    unconfigured: tr("Set the Olympus Infisical credentials on the server.", "Задай облікові дані Infisical для Olympus на сервері."),
    authenticated: tr("Identity authenticated. Project and environment permissions are pending verification.", "Ідентичність підтверджено. Права на проєкт і середовище ще треба перевірити."),
    denied: tr("Infisical rejected the identity credentials.", "Infisical відхилив облікові дані."),
    unavailable: tr("Infisical authentication is unavailable.", "Автентифікація Infisical недоступна."),
    "invalid-origin": tr("Use a supported Infisical Cloud endpoint on the server.", "Вкажи підтримуваний endpoint Infisical Cloud на сервері."),
  };
  const conf = {
    ...integrationDefaults[service],
    ...db.connections?.[service],
  };
  const changes = (db.audit || [])
    .filter(
      (e) =>
        e.scope === "cluster" ||
        e.label?.startsWith("Integration configured · "),
    )
    .slice()
    .sort((a, b) => b.time - a.time);
  return (
    <>
      <p>
        {tr(
          "Shared connections for all Helios projects · simulated connections",
          "Спільні підключення для всіх проєктів Helios · симуляція підключень",
        )}
      </p>
      <div className="modegrid">
        {integrations.map((s) => (
          <button key={s} aria-pressed={s === service} onClick={() => S(s)}>
            {s}
          </button>
        ))}
      </div>
      <section className="pad integration-settings">
        <Network />
        <h2>{service}</h2>
        <form
          key={service + JSON.stringify(conf)}
          onSubmit={(e) => {
            e.preventDefault();
            const f = new FormData(e.target);
            change(
              (d) => {
                (d.connections ??= {})[service] = {
                  endpoint: f.get("endpoint"),
                  ref: f.get("ref"),
                  active: f.get("active") === "on",
                };
              },
              "Integration configured · " + service,
              null,
            );
          }}
        >
          <fieldset disabled={!admin}>
            <label>
              {tr("Endpoint or organization", "Endpoint або організація")}
              <input name="endpoint" required defaultValue={conf.endpoint} />
            </label>
            <label>
              {tr("Credential reference", "Посилання на облікові дані")}
              <input
                name="ref"
                required
                pattern="ref://.+"
                defaultValue={conf.ref}
              />
            </label>
            <label className="check">
              <input
                type="checkbox"
                name="active"
                defaultChecked={conf.active !== false}
              />{" "}
              {tr("Enabled", "Увімкнено")}
            </label>
            <button className="btn" aria-disabled={busy}>
              {t("Зберегти")}
            </button>
          </fieldset>
        </form>
        {service === "Infisical" && admin && (
          <div className="tools">
            <button type="button" className="btn" disabled={probe === "pending"} onClick={async () => {
              setProbe("pending");
              try { setProbe((await api("integrations/infisical/check", {})).status); }
              catch { setProbe("unavailable"); }
            }}>{tr("Check Infisical identity", "Перевірити ідентичність Infisical")}</button>
            {probe && <span role="status">{probeLabels[probe]}</span>}
          </div>
        )}

      </section>
      <section>
        <div className="panelhead">
          <h2>{tr("Connection history", "Історія підключень")}</h2>
        </div>
        {changes.length ? (
          changes.map((e) => (
            <div className="entry" key={e.id}>
              <i />
              <span className="grow">
                <b>{e.label}</b>
                <small>{e.actor}</small>
              </span>
              <small>{new Date(e.time).toLocaleString(language())}</small>
            </div>
          ))
        ) : (
          <p className="empty">
            {tr(
              "Connection changes will appear here.",
              "Зміни підключень відображатимуться тут.",
            )}
          </p>
        )}
      </section>
    </>
  );
}
