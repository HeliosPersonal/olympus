import React, { useEffect, useState } from "react";
import { Activity, Server } from "lucide-react";
import { tr, language } from "../i18n.js";
import { api } from "../../data/demo/api.js";
import { initial, incidentData, triage } from "../../operations/incidents.js";
import { environmentsFor } from "../../operations/operations-data.js";
import { environmentName } from "../../deployment/targets.js";
import { displayRunner } from "../../workflow/runners.js";
import { reasonText, statusWord } from "../names.ts";
export function Monitoring({ source, ...props }) {
  return source?.kind === "core" ? <CoreIncidents {...props} /> : <DemoMonitoring {...props} />;
}
function DemoMonitoring({ p, admin, change, busy, enabled = true, route }) {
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
      <div className="tools incident-tools">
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

/** What the demo does with telemetry and triage has no source in the core yet. */
const needsTelemetry = () => tr("Needs OpenObserve access", "Потрібен доступ до OpenObserve");
/** How many incidents the core answers with, the newest first. */
const NEWEST = 200;
const when = (value) => new Date(value).toLocaleString(language() === "uk" ? "uk-UA" : "en-GB");

function CoreIncidents({ p, data, route }) {
  const [env, F] = useState("all");
  // Undefined until the first read of this project, which is not the same as no incidents.
  const list = data.incidents?.projectId === p.id ? data.incidents.list : null;
  const incidents = list ?? [];
  const sel = incidents.find((i) => i.id === route.split("/")[1]);
  const targets = [...new Set(incidents.map((i) => i.target))].sort();
  const envFilter = sel?.target ?? (targets.includes(env) ? env : "all");
  const shown = targets.filter((e) => envFilter === "all" || e === envFilter);
  const filtered = incidents.filter((i) => envFilter === "all" || i.target === envFilter);
  return (
    <>
      <div className="tools incident-tools">
        <small className="incident-intro">
          {tr(
            "Incidents recorded while a release was observed after its rollout.",
            "Інциденти, зафіксовані під час спостереження за релізом після розгортання.",
          )}
        </small>
        <label className="check">
          <input type="checkbox" checked={false} disabled readOnly />
          {tr("Auto-triage recurring incidents", "Автоаналіз повторних інцидентів")}
        </label>
        <small>{needsTelemetry()}</small>
        <select
          aria-label={tr("Environment", "Середовище")}
          value={envFilter}
          onChange={(e) => {
            F(e.target.value);
            location.hash = "monitor";
          }}
        >
          <option value="all">{tr("All environments", "Усі середовища")}</option>
          {targets.map((v) => (
            <option key={v} value={v}>
              {environmentName(v)}
            </option>
          ))}
        </select>
      </div>
      {incidents.length >= NEWEST && (
        <p role="note">
          {tr(
            `The list and the counts cover only the newest ${NEWEST} incidents of this project.`,
            `Список і лічильники охоплюють лише ${NEWEST} найновіших інцидентів цього проєкту.`,
          )}
        </p>
      )}
      <div className="gridcards">
        {shown.map((e) => (
          <section key={e}>
            <Activity />
            <h2>{environmentName(e)}</h2>
            <p>
              {tr("Incidents", "Інцидентів")}: {incidents.filter((i) => i.target === e).length}
            </p>
          </section>
        ))}
      </div>
      <section>
        <div className="panelhead">
          <h2>{tr("Incident inbox", "Інциденти")}</h2>
          <small>{filtered.length}</small>
        </div>
        {!list && !data.errors?.monitor && (
          <p className="empty" role="status">
            {tr("Loading incidents…", "Завантаження інцидентів…")}
          </p>
        )}
        {list && !filtered.length && (
          <p className="empty">
            {tr(
              "No incidents recorded for this environment.",
              "Інцидентів у цьому середовищі ще не зареєстровано.",
            )}
          </p>
        )}
        {filtered.map((i) => (
          <a href={"#monitor/" + i.id} key={i.id} className="row incident-row">
            <Server size={16} />
            <span className="grow">
              <small>
                {environmentName(i.target)} / {i.namespace}/{i.deployment}
              </small>
              <b>{i.summary}</b>
            </span>
            <small>{when(i.created_at)}</small> ↗
          </a>
        ))}
      </section>
      {sel && (
        <IncidentDetail
          project={p.id}
          incident={sel}
          observation={data.incidents?.observation?.id === sel.id ? data.incidents.observation : null}
        />
      )}
    </>
  );
}

function IncidentDetail({ project, incident: i, observation }) {
  return (
    <section className="pad incident-detail">
      <small>
        {environmentName(i.target)} · {statusWord(i.severity)} · {when(i.created_at)}
      </small>
      <h2>{i.summary}</h2>
      <p>
        {i.namespace}/{i.deployment} · {tr("signals", "сигнали")}: {i.signals.map(reasonText).join(", ")}
      </p>
      <dl className="target-info">
        <dt>{tr("Generation", "Покоління")}</dt>
        <dd>{i.generation}</dd>
        <dt>{tr("Image", "Образ")}</dt>
        <dd>{i.image_digest}</dd>
        <dt>{tr("Source revision", "Ревізія коду")}</dt>
        <dd>{i.source_sha}</dd>
        <dt>{tr("Observation", "Спостереження")}</dt>
        <dd>{statusWord(i.observation_status)}</dd>
      </dl>
      <p>
        <a href={`#poc/${encodeURIComponent(project)}/run/${encodeURIComponent(i.run_id)}`}>
          {tr("Release run", "Релізний запуск")} ↗
        </a>{" "}
        · <a href={"#task/" + i.run_task_id}>{tr("Released task", "Розгорнута задача")} ↗</a>
      </p>
      <h3>{tr("Incident task", "Задача інциденту")}</h3>
      {i.task_id ? (
        <a href={"#task/" + i.task_id}>
          {i.task_key} · {i.task_title} ↗
        </a>
      ) : (
        <p>
          {tr(
            "No new task: an incident task was already open for this target.",
            "Нової задачі немає: для цієї цілі вже була відкрита задача інциденту.",
          )}
        </p>
      )}
      <h3>{tr("Captured observations", "Збережені спостереження")}</h3>
      <Samples observation={observation} />
      <h3>{tr("Triage agent", "Агент діагностики")}</h3>
      <p>{needsTelemetry()}</p>
    </section>
  );
}

/** What the core stored while it watched the release; it answers counts, not the values. */
function Samples({ observation }) {
  const samples = observation?.samples;
  if (!samples) {
    return (
      <p>
        {tr(
          "No sample counts for this observation: a newer observation of the run may have replaced it.",
          "Немає лічильників вимірів цього спостереження: можливо, його замінило новіше спостереження запуску.",
        )}
      </p>
    );
  }
  return (
    <>
      <p>
        {tr("Rollout samples", "Вимірів розгортання")}: {samples.generation} ·{" "}
        {tr("Restart samples", "Вимірів перезапусків")}: {samples.restarts} ·{" "}
        {tr("Error ratio samples", "Вимірів частки помилок")}: {samples.error_ratio}
      </p>
      {observation.newest_sample_at && (
        <small>
          {tr("Newest sample", "Останній вимір")} · {when(observation.newest_sample_at)}
        </small>
      )}
    </>
  );
}
