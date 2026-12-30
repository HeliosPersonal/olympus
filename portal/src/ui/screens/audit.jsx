import React, { useState } from "react";
import { ChevronRight, Search } from "lucide-react";
import { t, tr, language } from "../i18n.js";
export function Audit({ tasks, taskId, eventId, open, db, project }) {
  const [q, Q] = useState(""),
    [limit, setLimit] = useState(40);
  const events = [
    ...tasks.flatMap((task) => task.log.map((e) => ({ ...e, task }))),
    ...(db.audit || []).filter(
      (e) =>
        e.project === project &&
        !e.label?.startsWith("Integration configured · "),
    ),
  ]
    .filter((e) => !taskId || e.task?.id === taskId)
    .sort((a, b) => b.time - a.time);
  const filtered = events.filter((e) =>
    [e.label, t(e.label), e.task?.id, e.artifact, e.actor]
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
              {selected.task.id} / {selected.node || tr("Task", "Задача")} ↗
            </button>
          )}
        </section>
      )}
      <section>
        <div className="panelhead">
          <h2>{tr("Event timeline", "Хронологія подій")}</h2>
          <small>
            {filtered.length} {tr("events", "подій")}
          </small>
        </div>
        {visible.map((e, i) => (
          <React.Fragment key={e.id}>
            {(i === 0 ||
              day.format(e.time) !== day.format(visible[i - 1].time)) && (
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
                  {e.task?.id || tr("Workspace", "Простір")}
                  {e.node
                    ? " · " +
                      t(
                        e.task?.graph?.find((n) => n.id === e.node)?.name ||
                          e.node,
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
        {!filtered.length && (
          <p className="empty">
            {tr("No matching events", "Подій не знайдено")}
          </p>
        )}
        {visible.length < filtered.length && (
          <div className="panelhead">
            <button className="btn" onClick={() => setLimit(limit + 40)}>
              {tr("Show older events", "Показати давніші події")}
            </button>
          </div>
        )}
      </section>
    </>
  );
}
