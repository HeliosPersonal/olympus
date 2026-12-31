// What the owner can do with a task from its screen: the demo changes the limit and starts the run.
import React, { useState } from "react";
import { Play, X } from "lucide-react";
import { t as tx, tr } from "../i18n.js";
import { B } from "../common.jsx";
import { canRerun } from "../run-actions.tsx";
import { priorityName } from "../../data/core/task-actions.js";
import { stepName } from "../names.ts";

export function TaskActions({ part, ...props }) {
  if (part === "budget") return <Budget {...props} />;
  if (props.source.kind !== "core") return <Start {...props} />;
  // A core task has these from the first load of its screen.
  if (!props.admin || !props.task.core) return null;
  return <Controls key={props.task.id} {...props} />;
}
const LIVE_RUNS = new Set(["running", "blocked", "cancelling"]);
const PRIORITIES = [
  ["high", "High", "Високий"],
  ["normal", "Normal", "Звичайний"],
  ["low", "Low", "Низький"],
];
/** Queue, start, cancel and rerun of a core task. */
function Controls({ actions, task }) {
  const view = task.core;
  const [chosen, choose] = useState(null),
    [pending, setPending] = useState(false);
  const priority = chosen ?? actions.chosenPriority(task.id) ?? priorityName(view.priority);
  const run = async (action) => {
    setPending(true);
    await action();
    setPending(false);
  };
  const queueable = view.queueable && (view.state === "draft" || view.state === "backlog");
  const briefed = !!task.brief.trim() && !!task.criteria.trim();
  const live = LIVE_RUNS.has(view.latest_run?.status);
  const detail = task.runDetail;
  const rerunnable = detail ? detail.steps.filter((step) => canRerun(detail.run, step, detail.steps)) : [];
  const name = (key) => stepName(key, task.graph?.find((node) => node.id === key)?.name);
  return (
    <>
      {queueable && (
        <>
          <label style={{ display: "flex", alignItems: "center", gap: 8 }}>
            {tr("Priority", "Пріоритет")}
            <select value={priority} onChange={(e) => choose(e.target.value)}>
              {PRIORITIES.map(([value, en, uk]) => (
                <option value={value} key={value}>
                  {tr(en, uk)}
                </option>
              ))}
            </select>
          </label>
          <B
            primary={view.state === "draft"}
            isDisabled={!briefed}
            isPending={pending}
            onClick={() => run(() => actions.queueTask(task, priority))}
          >
            {tr("Queue", "У чергу")}
          </B>
          {!briefed && (
            <small>
              {tr("A brief is needed before queueing.", "Щоб поставити в чергу, потрібен опис.")}
            </small>
          )}
        </>
      )}
      {view.state === "backlog" && (
        <B primary isPending={pending} onClick={() => run(() => actions.startTask(task))}>
          <Play size={14} /> {tr("Start run", "Запустити")}
        </B>
      )}
      {rerunnable.map((step) => (
        <B key={step.id} isPending={pending} onClick={() => run(() => actions.rerunFromStep(task, step.node_key))}>
          {tr("Rerun from", "Перезапустити з")} {name(step.node_key)}
        </B>
      ))}
      {view.state !== "done" && !live && (
        <B isPending={pending} onClick={() => run(() => actions.cancelTask(task))}>
          {tr("Cancel task", "Скасувати задачу")}
        </B>
      )}
    </>
  );
}
function Start({ source, actions, admin, busy, task }) {
  if (!admin || !source.can("startTask") || task.status !== "backlog") return null;
  return (
    <B primary isPending={busy} onClick={() => actions.startTask(task.id)}>
      <Play size={14} /> {tx("Запустити")}{" "}
    </B>
  );
}
function Budget({ source, actions, admin, busy, task, modal, openModal, fail, msg }) {
  if (!admin || !source.can("setBudget")) return null;
  const core = source.kind === "core";
  const clear = async () => {
    if (await actions.setBudget(task.id, null)) openModal("");
  };
  return (
    <>
      <B onClick={() => openModal("budget")}>{tx("Змінити ліміт")}</B>
      {modal === "budget" && (
        <div className="overlay">
          <form
            className="dialog"
            onSubmit={async (e) => {
              e.preventDefault();
              const v = new FormData(e.target).get("value").trim();
              if (!v) return;
              const amount = Number(v);
              if (!Number.isFinite(amount) || amount <= 0)
                return fail("Потрібен додатний ліміт.");
              if (await actions.setBudget(task.id, amount)) openModal("");
            }}
          >
            <div className="panelhead">
              <h2>{tx("Ліміт задачі")}</h2>
              <button
                type="button"
                onClick={() => openModal("")}
                aria-label={tx("Закрити")}
              >
                <X />
              </button>
            </div>
            <label>
              {tx("Бюджет, USD")}
              <input
                autoFocus
                required
                name="value"
                type="number"
                step=".001"
                min=".001"
                defaultValue={task.budget ?? ""}
              />
            </label>
            {core && (
              <small>
                {tr(
                  "The next start gets this limit; a running run keeps its own. The core records it and does not stop a run that passes it.",
                  "Наступний запуск отримає цей ліміт; поточний запуск зберігає свій. Ядро записує ліміт і не зупиняє запуск, що його перевищив.",
                )}
              </small>
            )}
            {msg && <p>{tx(msg)}</p>}
            <button className="btn primary" aria-disabled={busy}>
              {tx("Зберегти")}
            </button>
            {core && task.budget != null && (
              <B onClick={clear}>{tr("Remove limit", "Прибрати ліміт")}</B>
            )}
          </form>
        </div>
      )}
    </>
  );
}
