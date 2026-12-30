// The New task dialog.
import React, { useState } from "react";
import { ArrowRight } from "lucide-react";
import { t, tr } from "../i18n.js";
import { Dialog, fields, modes } from "../panels.jsx";
export function TaskForm({ close, create, project, busy, source }) {
  // The demo proposes a limit; a core task has none until the owner enters one.
  const core = source.kind === "core";
  const [mode, S] = useState("feature"),
    [values, V] = useState({}),
    [error, E] = useState(""),
    // A draft the core created and whose brief it then refused.
    [draft, Draft] = useState(null),
    [saving, Saving] = useState(false);
  const set = (k, v) => V({ ...values, [k]: v });
  return (
    <Dialog wide close={close} label={tr("New task", "Нова задача")}>
      <form
        className="dialogbody"
        onSubmit={async (e) => {
          e.preventDefault();
          if (
            !values.title?.trim() ||
            !values[mode + 0]?.trim() ||
            !values[mode + 1]?.trim()
          ) {
            E(
              tr(
                "Complete the brief before saving.",
                "Заповни опис перед збереженням.",
              ),
            );
            return;
          }
          if (saving) return;
          Saving(true);
          E("");
          try {
            await create({
              draft,
              title: values.title.trim(),
              mode,
              brief: values[mode + 0].trim(),
              criteria: values[mode + 1].trim(),
              priority: values.priority || "normal",
              budget: core ? Number(values.budget) || null : Number(values.budget || 2),
            });
          } catch (e) {
            if (e.draft) Draft(e.draft);
            E(
              e.draft
                ? e.message +
                    " · " +
                    tr(
                      "The draft is saved without its brief. Create task tries again.",
                      "Чернетку збережено без опису. «Створити задачу» повторить спробу.",
                    )
                : e.message,
            );
          } finally {
            Saving(false);
          }
        }}
      >
        <small>
          {project.name} / {tr("TASK INTAKE", "НОВА ЗАДАЧА")}
        </small>
        <div className="modegrid">
          {modes.map(([id, en, uk, I]) => (
            <button
              type="button"
              aria-pressed={mode === id}
              key={id}
              onClick={() => S(id)}
            >
              <I size={18} />
              {tr(en, uk)}
            </button>
          ))}
        </div>
        <label>
          {t("Назва")}
          <input
            data-dialog-focus
            required
            maxLength={180}
            value={values.title || ""}
            onChange={(e) => set("title", e.target.value)}
          />
        </label>
        {fields[mode].map(([en, uk], i) => (
          <label key={mode + i}>
            {tr(en, uk)}
            <textarea
              required
              rows={2}
              value={values[mode + i] || ""}
              onChange={(e) => set(mode + i, e.target.value)}
            />
          </label>
        ))}
        <div className="fields">
          <label>
            {tr("Priority", "Пріоритет")}
            <select
              value={values.priority || "normal"}
              onChange={(e) => set("priority", e.target.value)}
            >
              {["low", "normal", "high"].map((k, i) => (
                <option value={k} key={k}>
                  {tr(
                    ["Low", "Normal", "High"][i],
                    ["Низький", "Звичайний", "Високий"][i],
                  )}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t("Бюджет, USD")}
            <input
              type="number"
              step=".001"
              min=".001"
              required={!core}
              placeholder={core ? "—" : undefined}
              value={values.budget ?? (core ? "" : 2)}
              onChange={(e) => set("budget", e.target.value)}
            />
          </label>
        </div>
        {core && (
          <small>
            {tr(
              "The budget is optional. Priority applies when you queue the task.",
              "Бюджет необов’язковий. Пріоритет застосовується, коли ставите задачу в чергу.",
            )}
          </small>
        )}
        <div className="dialogfoot">
          <small>
            {tr(
              "Starts in backlog · no execution costs",
              "Створюється у беклозі · без витрат",
            )}
          </small>
          <button className="btn primary" aria-disabled={busy || saving}>
            {tr("Create task", "Створити задачу")} <ArrowRight size={14} />
          </button>
        </div>
        {error && <p role="alert">{error}</p>}
      </form>
    </Dialog>
  );
}
