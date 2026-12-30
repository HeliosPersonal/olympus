// What the owner can do with a task from its screen: the demo changes the limit and starts the run.
import React from "react";
import { Play, X } from "lucide-react";
import { t as tx } from "../i18n.js";
import { B } from "../common.jsx";

export function TaskActions({ part, ...props }) {
  return part === "budget" ? <Budget {...props} /> : <Start {...props} />;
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
            {msg && <p>{tx(msg)}</p>}
            <button className="btn primary" aria-disabled={busy}>
              {tx("Зберегти")}
            </button>
          </form>
        </div>
      )}
    </>
  );
}
