// The Task screen: header tools, the brief, task actions and the run.
import React, { useState } from "react";
import { t as tx, tr } from "../i18n.js";
import { fields, modeName } from "../panels.jsx";
import { B, Tag, money, taskKey } from "../common.jsx";
import { TaskActions } from "./task-actions.jsx";
import { TaskRun } from "./task-run.jsx";
import { priorityName } from "../../data/core/task-actions.js";
import { reasonText } from "../names.ts";

export function Task(props) {
  const { source, task } = props;
  const run = task.runDetail?.run;
  return (
    <>
      <div className="tools taskbar">
        <div className="taskmeta">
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
        </div>
        <div className="taskactions">
          <TaskActions {...props} part="start" />
        </div>
      </div>
      {run?.status === "blocked" && run.status_reason && (
        <div role="alert" className="error">
          {tr("Run blocked", "Запуск заблоковано")}: {reasonText(run.status_reason)}
        </div>
      )}
      {source.kind === "core" ? (
        <CoreBrief key={task.id} {...props} />
      ) : (
        <Brief task={task} />
      )}
      <TaskRun {...props} />
    </>
  );
}
// The brief of the core keeps the task's type in its notes, as the New task dialog writes it.
const typeOf = (task) => /^Type: (feature|bug|research)\b/.exec(task.core?.brief?.notes ?? "")?.[1];
const priorityLabel = (name) =>
  tr(name, { low: "низький", normal: "звичайний", high: "високий" }[name]);
/** Reads the brief like the demo does; the owner edits it while the task can still be queued. */
function CoreBrief({ task, actions, admin }) {
  const [draft, Draft] = useState(null),
    [saving, Saving] = useState(false);
  const view = task.core;
  const editable =
    !!view && admin && view.queueable && (view.state === "draft" || view.state === "backlog");
  const saved = { result: task.brief, criteria: task.criteria };
  // A task without a brief offers the fields at once.
  const form = editable ? (draft ?? (!task.brief && !task.criteria ? saved : null)) : null;
  const mode = typeOf(task);
  const labels = mode ? fields[mode] : [["Expected result", "Очікуваний результат"], ["Acceptance criteria", "Критерії приймання"]];
  const chosen = view?.state === "draft" ? actions.chosenPriority?.(task.id) : null;
  const revision = form?.revision ?? task.revision;
  const edit = (change) => Draft({ ...saved, ...draft, revision, ...change });
  const save = async (event) => {
    event.preventDefault();
    if (saving) return;
    Saving(true);
    if (await actions.editBrief(task, { ...form, revision })) Draft(null);
    Saving(false);
  };
  return (
    <section className="pad brief">
      <small>
        {mode && <>{modeName(mode)} · </>}
        {tr("Priority", "Пріоритет")} / {priorityLabel(chosen ?? priorityName(task.priority))}
      </small>
      {form ? (
        <form className="form-stack" onSubmit={save}>
          {["result", "criteria"].map((name, i) => (
            <label key={name}>
              {tr(...labels[i])}
              <textarea rows={3} required value={form[name]} onChange={(e) => edit({ [name]: e.target.value })} />
            </label>
          ))}
          <small>{tr("One acceptance criterion per line.", "Кожен критерій приймання — з нового рядка.")}</small>
          {revision !== task.revision && (
            <p>
              {tr(
                "The task changed since you started editing. Cancel to read it again.",
                "Задачу змінено після початку редагування. Скасуйте, щоб прочитати її знову.",
              )}
            </p>
          )}
          <div className="actions">
            <button className="btn primary" aria-disabled={saving}>
              {tr("Save brief", "Зберегти опис")}
            </button>
            {draft && (
              <B onClick={() => Draft(null)}>{tr("Cancel", "Скасувати")}</B>
            )}
          </div>
        </form>
      ) : (
        <>
          {[task.brief, task.criteria].map((text, i) => (
            <div key={i}>
              <h3>{tr(...labels[i])}</h3>
              <p className="verbatim">{text || "—"}</p>
            </div>
          ))}
          {editable && (
            <B onClick={() => Draft({ ...saved, revision: task.revision })}>
              {tr("Edit brief", "Редагувати опис")}
            </B>
          )}
        </>
      )}
    </section>
  );
}
function Brief({ task }) {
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
