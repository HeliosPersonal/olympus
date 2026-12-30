// The Task screen: header tools, the brief, task actions and the run.
import React from "react";
import { t as tx, tr } from "../i18n.js";
import { fields, modeName } from "../panels.jsx";
import { Tag, money, taskKey } from "../common.jsx";
import { TaskActions } from "./task-actions.jsx";
import { TaskRun } from "./task-run.jsx";

export function Task(props) {
  const { source, task } = props;
  return (
    <>
      <div className="tools">
        <span className="mono">{taskKey(task)}</span>
        <Tag s={task.status} />
        <span>
          {tx("Бюджет")} {money(task.budget)}
        </span>
        <TaskActions {...props} part="budget" />
        <a href={"#audit/" + task.id}>
          {tr("Trace events", "Аудит подій")} ↗
        </a>
        {task.incident && (
          <a href={"#monitor/" + task.incident}>{task.incident} ↗</a>
        )}
        {source.kind === "core" && (
          <a href={`#poc/${task.project}/task/${task.id}`}>
            {tr("Open in Tasks: brief, queue, start", "Відкрити в «Задачах»: опис, черга, запуск")} ↗
          </a>
        )}
        <TaskActions {...props} part="start" />
      </div>
      <Brief task={task} />
      <TaskRun {...props} />
    </>
  );
}
function CoreBrief({ task }) {
  if (!task.brief && !task.criteria) return null;
  return (
    <section className="pad">
      <small>{tr("BRIEF", "ОПИС")}</small>
      <h3>{tr("Expected result", "Очікуваний результат")}</h3>
      <p className="verbatim">{task.brief || "—"}</p>
      <h3>{tr("Acceptance criteria", "Критерії приймання")}</h3>
      <p className="verbatim">{task.criteria || "—"}</p>
    </section>
  );
}
function Brief({ task }) {
  // A core task has no demo intake mode.
  if (!task.mode) return <CoreBrief task={task} />;
  return (
    <section className="pad">
      <small>
        {modeName(task.mode)} · {tr("Priority", "Пріоритет")} /{" "}
        {tr(
          task.priority,
          { low: "низький", normal: "звичайний", high: "високий" }[
            task.priority
          ],
        )}
      </small>
      {fields[task.mode].map(([en, uk], i) => (
        <div key={en}>
          <h3>{tr(en, uk)}</h3>
          <p className="verbatim">{i ? task.criteria : task.brief}</p>
        </div>
      ))}
    </section>
  );
}
