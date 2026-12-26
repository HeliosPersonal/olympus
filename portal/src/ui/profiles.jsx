import React, { useState } from "react";
import {
  Bot,
  ChevronRight,
  Code2,
  Cpu,
  GitBranch,
  ShieldCheck,
  FlaskConical,
  ScanEye,
  ListChecks,
} from "lucide-react";
import {
  execution,
  displayRunner,
  runners,
  operationalProfiles,
} from "../workflow/runners.js";
import { tr, t } from "./i18n.js";
const roleIcons = {
  analyst: ListChecks,
  dev: Code2,
  qa: FlaskConical,
  oracle: ScanEye,
  release: GitBranch,
  human: ShieldCheck,
};
export function Profiles({ project, admin, save, busy }) {
  const [id, select] = useState("dev");
  const profiles = {
    ...project.profiles,
    ...Object.fromEntries(
      Object.entries(operationalProfiles).map(([id, fallback]) => [
        id,
        project.profiles[id] || fallback,
      ]),
    ),
  };
  return (
    <div className="profiles-layout">
      <section className="role-list">
        <div className="panelhead">
          <h2>{tr("Agent roles", "Ролі агентів")}</h2>
          <small>{Object.keys(profiles).length}</small>
        </div>
        {Object.entries(profiles).map(([key, profile]) => {
          const Icon = roleIcons[key] || Bot;
          return (
            <button
              key={key}
              className={"role-row " + (key === id ? "chosen" : "")}
              aria-pressed={key === id}
              onClick={() => select(key)}
            >
              <span className="role-symbol">
                <Icon size={17} />
              </span>
              <span className="grow">
                <b>{t(profile.name)}</b>
                <small>{displayRunner(execution(profile))}</small>
              </span>
              <ChevronRight size={14} />
            </button>
          );
        })}
      </section>
      <Editor
        key={project.id + id}
        role={id}
        profile={profiles[id]}
        admin={admin}
        busy={busy}
        save={(values) => save(id, values)}
      />
    </div>
  );
}
function Editor({ role, profile, admin, busy, save }) {
  const current = execution(profile),
    [draft, D] = useState({ ...current, prompt: profile.prompt || "" }),
    [status, S] = useState("");
  const editable = !!runners[current.runner],
    patch = (values) => {
      D({ ...draft, ...values });
      S("");
    };
  const dirty =
    ["runner", "model", "adapter"].some((k) => draft[k] !== current[k]) ||
    draft.prompt !== (profile.prompt || "");
  return (
    <section className="profile-sheet">
      <div className="sheet-head">
        <span className="symbol-square">
          <Cpu size={21} />
        </span>
        <div>
          <small>{tr("AGENT PROFILE", "ПРОФІЛЬ АГЕНТА")}</small>
          <h2>{t(profile.name)}</h2>
        </div>
      </div>
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          if (
            await save({
              ...draft,
              model: draft.model.trim(),
              adapter: draft.adapter.trim(),
            })
          )
            S(tr("Saved for new runs", "Збережено для нових запусків"));
        }}
      >
        <fieldset disabled={!admin} className="form-stack">
          <div className="form-pair">
            <label>
              {tr("Execution runtime", "Виконавець")}
              <select
                disabled={!editable}
                value={draft.runner}
                onChange={(e) => {
                  const runner = e.target.value;
                  patch({
                    runner,
                    adapter: runner === "custom" ? "" : runner,
                    model: runners[runner].models[0] || "",
                  });
                }}
              >
                {editable ? (
                  Object.entries(runners).map(([id, r]) => (
                    <option key={id} value={id}>
                      {r.name}
                    </option>
                  ))
                ) : (
                  <option value={current.runner}>
                    {displayRunner(current)}
                  </option>
                )}
              </select>
            </label>
            <label>
              {t("Модель")}
              <input
                disabled={!editable}
                required
                pattern=".*\S.*"
                list={"models-" + role}
                value={draft.model}
                onChange={(e) => patch({ model: e.target.value })}
              />
              <datalist id={"models-" + role}>
                {runners[draft.runner]?.models.map((m) => (
                  <option key={m} value={m} />
                ))}
              </datalist>
            </label>
          </div>
          {draft.runner === "custom" && (
            <label>
              {tr("Adapter ID", "Ідентифікатор адаптера")}
              <input
                required
                pattern="[a-zA-Z0-9._\-]+"
                placeholder="team-runner"
                value={draft.adapter}
                onChange={(e) => patch({ adapter: e.target.value })}
              />
            </label>
          )}
          <label>
            {t("Інструкція")}
            <textarea
              rows={5}
              value={draft.prompt}
              placeholder={tr(
                "Describe how this role should carry out its work…",
                "Опиши, як ця роль має виконувати роботу…",
              )}
              onChange={(e) => patch({ prompt: e.target.value })}
            />
          </label>
        </fieldset>
        <div className="sheet-foot">
          <small role="status">
            {status || tr("Applies to new runs", "Для нових запусків")}
          </small>
          {admin && (
            <button className="btn primary" disabled={!dirty} aria-disabled={busy}>
              {tr("Save profile", "Зберегти профіль")}
            </button>
          )}
        </div>
      </form>
    </section>
  );
}
