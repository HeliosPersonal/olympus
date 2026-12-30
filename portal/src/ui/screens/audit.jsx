import React, { useState } from "react";
import { ChevronRight, Search } from "lucide-react";
import { t, tr, language } from "../i18n.js";
import { taskKey } from "../common.jsx";
import { actorText, eventText, stepName } from "../names.ts";
/** The demo's events: the task logs and the workspace audit. */
const recorded = (tasks, db, project) => [
  ...tasks.flatMap((task) => task.log.map((e) => ({ ...e, task }))),
  ...(db.audit || []).filter(
    (e) =>
      e.project === project &&
      !e.label?.startsWith("Integration configured · "),
  ),
];
/** The core's events in the same shape. A task that left the board has no `task` to open. */
const fromCore = (events, tasks) =>
  events.map((e) => ({
    ...e,
    // The filter still finds an event by its internal name.
    kind: e.label,
    label: eventText(e.label),
    actor: actorText(e.actor),
    time: Date.parse(e.time),
    node: e.node_key,
    task: tasks.find((task) => task.id === e.task_id),
  }));

export function Audit({ source, actions, tasks, taskId, eventId, open, db, project }) {
  const [q, Q] = useState(""),
    [limit, setLimit] = useState(40),
    [asking, Asking] = useState(false);
  const core = source.kind === "core";
  const list = core && db.events?.projectId === project ? db.events : null;
  const events = (core ? fromCore(list?.events ?? [], tasks) : recorded(tasks, db, project))
    .filter((e) => !taskId || (e.task?.id ?? e.task_id) === taskId)
    .sort((a, b) => b.time - a.time);
  const filtered = events.filter((e) =>
    [e.label, e.kind, t(e.label), e.task?.id, e.task?.key, e.artifact, e.actor]
      .join(" ")
      .toLowerCase()
      .includes(q.trim().toLowerCase()),
  );
  const visible = filtered.slice(0, limit);
  const day = new Intl.DateTimeFormat(language(), {
    weekday: "short",
    day: "numeric",
    month: "short",
    year: "numeric",
  });
  const clock = new Intl.DateTimeFormat(language(), {
    hour: "2-digit",
    minute: "2-digit",
  });
  const selected = events.find((e) => e.id === eventId);
  // The core pages the events itself, so everything it sent is shown.
  const shown = core ? filtered : visible;
  const older = core ? !!list?.next_before : visible.length < filtered.length;
  const showOlder = async () => {
    if (!core) return setLimit(limit + 40);
    Asking(true);
    await actions.olderEvents();
    Asking(false);
  };
  return (
    <>
      <div className="tools">
        <label className="searchbox">
          <Search size={16} aria-hidden="true" />
          <input
            aria-label={tr("Filter events", "Фільтр подій")}
            placeholder={tr(
              "Filter by task, event or artifact…",
              "Фільтр за задачею, подією чи артефактом…",
            )}
            value={q}
            onChange={(e) => {
              Q(e.target.value);
              setLimit(40);
            }}
          />
        </label>
        {taskId && <a href="#audit">{tr("All events", "Усі події")} ↗</a>}
      </div>
      {selected && (
        <section className="pad evidence">
          <small>{tr("EVENT RECORD", "ЗАПИС АУДИТУ")}</small>
          <h2>{t(selected.label)}</h2>
          <p>
            {selected.id} · {new Date(selected.time).toLocaleString(language())}
          </p>
          <small>
            {t(selected.actor) || tr("Workflow runtime", "Рушій workflow")}
            {selected.from && selected.to && (
              <>
                {" "}
                · {selected.from} → {selected.to}
              </>
            )}
          </small>
          {selected.incident && (
            <a href={"#monitor/" + selected.incident}>{selected.incident} ↗</a>
          )}
          {selected.initiator && (
            <p>
              {tr("Initiated by", "Ініціатор")} · {t(selected.initiator)}
            </p>
          )}
          {selected.task && (
            <button
              className="btn"
              onClick={() => open(selected.task, selected.node)}
            >
              {taskKey(selected.task)} / {selected.node ? stepName(selected.node) : tr("Task", "Задача")} ↗
            </button>
          )}
        </section>
      )}
      <section>
        <div className="panelhead">
          <h2>{tr("Event timeline", "Хронологія подій")}</h2>
          <small>
            {filtered.length}{" "}
            {core && older
              ? tr("loaded", "завантажено")
              : filtered.length === 1
                ? tr("event", "подія")
                : tr("events", "подій")}
          </small>
        </div>
        {shown.map((e, i) => (
          <React.Fragment key={e.id}>
            {(i === 0 ||
              day.format(e.time) !== day.format(shown[i - 1].time)) && (
              <h3 className="audit-day">{day.format(e.time)}</h3>
            )}
            <a
              key={e.id}
              className="entry auditrow"
              href={"#audit/" + (e.task?.id || "_") + "/" + e.id}
            >
              <i />
              <span className="grow">
                <small>
                  {e.task ? taskKey(e.task) : tr("Workspace", "Простір")}
                  {e.node
                    ? " · " +
                      stepName(
                        e.node,
                        t(e.task?.graph?.find((n) => n.id === e.node)?.name),
                      )
                    : ""}{" "}
                  {e.attempt ? " / " + e.attempt : ""}
                </small>
                <b>{t(e.label)}</b>
                <small>{e.artifact || t(e.actor)}</small>
              </span>
              <small>{clock.format(e.time)}</small>
              <ChevronRight size={14} />
            </a>
          </React.Fragment>
        ))}
        {core && !list && (
          <p className="empty" role="status">
            {tr("Loading events…", "Завантаження подій…")}
          </p>
        )}
        {!filtered.length && (!core || list) && (
          <p className="empty">
            {core && older
              ? tr("No match in the loaded events", "Серед завантажених подій збігів немає")
              : tr("No matching events", "Подій не знайдено")}
          </p>
        )}
        {older && (
          <div className="panelhead">
            <button className="btn" aria-disabled={asking} onClick={() => !asking && showOlder()}>
              {tr("Show older events", "Показати давніші події")}
            </button>
          </div>
        )}
      </section>
    </>
  );
}
