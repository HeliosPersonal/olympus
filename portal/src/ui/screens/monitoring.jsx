import React, { useEffect, useState } from "react";
import { Activity, Server } from "lucide-react";
import { tr, language } from "../i18n.js";
import { api } from "../../data/demo/api.js";
import { initial, incidentData, triage } from "../../operations/incidents.js";
import { environmentsFor } from "../../operations/operations-data.js";
import { environmentName } from "../../deployment/targets.js";
import { displayRunner } from "../../workflow/runners.js";
export function Monitoring({ p, admin, change, busy, enabled = true, route }) {
  const [lastSync, sync] = useState(null),
    [unavailable, setUnavailable] = useState(false),
    [env, F] = useState("all");
  const [signals, Signals] = useState({ groups: [], samples: [] });
  useEffect(() => {
    let alive = true;
    const poll = () =>
      api("telemetry")
        .then((s) => {
          if (alive) {
            Signals(s);
            sync(Date.now());
            setUnavailable(false);
          }
        })
        .catch(() => {
          if (alive) setUnavailable(true);
        });
    poll();
    const timer = setInterval(poll, 3000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);
  const incidents = (p.incidents || initial(p.id)).map((inc, i) => ({
      ...inc,
      count:
        (inc.count || 1) +
        (signals.groups.find((s) => s.project === p.id && s.slot === i)
          ?.count || 0),
    })),
    sel = incidents.find((x) => x.id === route.split("/")[1]);
  const active = incidents.filter((i) => !i.archived),
    envFilter = sel?.env || env;
  const filtered = active.filter(
    (i) => envFilter === "all" || i.env === envFilter,
  );

  const update = (label, fn) =>
    change(
      (d, pr) =>
        fn(
          incidentData(pr).find((x) => x.id === sel?.id),
          d,
          pr,
        ),
      label,
    );
  return (
    <>
      <div className="tools">
        <span
          className={"signal" + (!enabled || unavailable ? " offline" : "")}
        />{" "}
        {tr("Simulated telemetry", "Симуляція телеметрії")}{" "}
        <small role="status">
          {!enabled
            ? tr("Collection paused", "Збір вимкнено")
            : unavailable
              ? tr("Connection unavailable", "Немає зв’язку")
              : lastSync
                ? tr("Synced", "Оновлено") +
                  " " +
                  new Date(lastSync).toLocaleTimeString(language())
                : tr("Connecting…", "Підключення…")}
        </small>
        <label className="check">
          <input
            type="checkbox"
            checked={p.autoTriage !== false}
            disabled={!admin}
            aria-disabled={busy || !admin}
            onChange={(e) =>
              change((_, pr) => {
                pr.autoTriage = e.target.checked;
              }, "Automatic triage changed")
            }
          />
          {tr(
            "Auto-triage recurring incidents",
            "Автоаналіз повторних інцидентів",
          )}
        </label>
        <select
          aria-label={tr("Environment", "Середовище")}
          value={envFilter}
          onChange={(e) => {
            F(e.target.value);
            location.hash = "monitor";
          }}
        >
          <option value="all">
            {tr("All environments", "Усі середовища")}
          </option>
          {environmentsFor(p).map((v) => (
            <option key={v} value={v}>{environmentName(v)}</option>
          ))}
        </select>
      </div>
      <div className="gridcards">
        {environmentsFor(p)
          .filter((e) => envFilter === "all" || envFilter === e)
          .map((e) => (
            <section key={e}>
              <Activity />
              <h2>{e}</h2>
              <p>
                {active.filter((i) => i.env === e).length}{" "}
                {tr("incident groups", "групи інцидентів")}
              </p>
            </section>
          ))}
      </div>
      <section>
        <div className="panelhead">
          <h2>{tr("Incident inbox", "Інциденти")}</h2>
          <small>OTel · demo</small>
        </div>
        {!filtered.length && (
          <p className="empty">
            {tr(
              "No incidents recorded for this environment.",
              "Інцидентів у цьому середовищі ще не зареєстровано.",
            )}
          </p>
        )}
        {filtered.map((i) => (
          <a href={"#monitor/" + i.id} key={i.id} className="row">
            <Server size={16} />
            <span className="grow">
              <small>
                {i.env} / {i.type} / {i.resource}
              </small>
              <b>{i.error}</b>
            </span>
            <small>×{i.count}</small> ↗
          </a>
        ))}
      </section>
      {sel && (
        <section className="pad incident-detail">
          <small>
            {sel.id} · {sel.env} ·{" "}
            {sel.archived ? tr("Archived", "Архів") : sel.severity || "error"}
          </small>
          <h2>{sel.error}</h2>
          <p>
            {sel.namespace ? sel.namespace + "/" : ""}
            {sel.resource} · {sel.metric} = {sel.value} {sel.unit}
          </p>
          <pre>{sel.stack.split(" → ").join("\n  ↳ ")}</pre>
          <small>trace_id {sel.trace}</small>
          <h3>{tr("Captured observations", "Збережені спостереження")}</h3>
          {signals.samples
            .filter(
              (s) => s.project === p.id && s.slot === incidents.indexOf(sel),
            )
            .slice(0, 4)
            .map((s) => (
              <div className="entry" key={s.trace}>
                <small>
                  {new Date(s.time).toLocaleTimeString(language())} ·{" "}
                  {sel.metric} {s.value}
                  {sel.unit} · {s.trace}
                </small>
              </div>
            ))}
          <small>
            {tr("Initial sample", "Початковий зразок")} · {sel.type} /{" "}
            {sel.namespace ? sel.namespace + "/" : ""}
            {sel.resource} · {sel.metric} = {sel.value}
            {sel.unit}
          </small>
          <h3>{tr("Triage agent", "Агент діагностики")}</h3>
          {sel.execution && (
            <small>
              {displayRunner(sel.execution)} · {sel.execution.model}
            </small>
          )}
          {sel.analysis && (
            <p>
              {tr("Hypothesis", "Гіпотеза")} · {sel.analysis}.{" "}
              {sel.verified
                ? tr(
                    "Corroborated with simulated evidence.",
                    "Підтверджено демодоказами.",
                  )
                : tr(
                    "Needs independent evidence.",
                    "Потрібні незалежні докази.",
                  )}
            </p>
          )}
          {sel.verified && (
            <p>
              {tr("Evidence", "Доказ")} · {sel.evidence}
            </p>
          )}
          {admin && !sel.task && !sel.archived && (
            <button
              className="btn primary"
              aria-disabled={busy}
              onClick={() =>
                update("Incident triage", (inc, d, pr) => {
                  triage(inc, d, pr);
                })
              }
            >
              {!sel.analysis
                ? tr("Analyze exception", "Аналізувати виняток")
                : !sel.verified
                  ? tr("Verify hypothesis", "Перевірити гіпотезу")
                  : tr(
                      "Create fix in backlog",
                      "Створити виправлення у беклозі",
                    )}
            </button>
          )}
          {sel.task && <a href={"#task/" + sel.task}>{sel.task} ↗</a>}
        </section>
      )}
    </>
  );
}
