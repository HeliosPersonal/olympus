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
  Search,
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

const coreRoles = {
  explorer: { icon: Search, name: () => tr("Explorer", "Дослідник") },
  analyst: { icon: ListChecks, name: () => t("Бізнес-аналітик") },
  developer: { icon: Code2, name: () => t("Розробник") },
  qa: { icon: FlaskConical, name: () => t("Тестувальник") },
  oracle: { icon: ScanEye, name: () => "Oracle" },
};
const MODELS = ["claude-haiku-4-5", "claude-sonnet-5"];

/** The published profiles of the Olympus core: agents run on Claude Code only. */
export function CoreProfiles({ project, admin, save }) {
  const [id, select] = useState("developer");
  const roles = project.roles;
  if (!roles) {
    return (
      <section className="pad" role="status">
        {tr("Loading role profiles…", "Завантажуємо профілі ролей…")}
      </section>
    );
  }
  const chosen = roles.find((r) => r.role === id) ?? roles[0];
  return (
    <div className="profiles-layout">
      <section className="role-list">
        <div className="panelhead">
          <h2>{tr("Agent roles", "Ролі агентів")}</h2>
          <small>{roles.length}</small>
        </div>
        {roles.map(({ role, profile }) => {
          const Icon = coreRoles[role]?.icon || Bot;
          return (
            <button
              key={role}
              className={"role-row " + (role === chosen.role ? "chosen" : "")}
              aria-pressed={role === chosen.role}
              onClick={() => select(role)}
            >
              <span className="role-symbol">
                <Icon size={17} />
              </span>
              <span className="grow">
                <b>{coreRoles[role]?.name() ?? role}</b>
                <small>{profile ? profile.model : tr("No profile", "Немає профілю")}</small>
              </span>
              <ChevronRight size={14} />
            </button>
          );
        })}
      </section>
      <CoreEditor
        key={chosen.role}
        role={chosen.role}
        profile={chosen.profile}
        admin={admin}
        save={(values) => save(chosen.role, values)}
      />
    </div>
  );
}

function CoreEditor({ role, profile, admin, save }) {
  // Without a draft the sheet follows the latest revision; a draft remembers the one it started from.
  const [draft, setDraft] = useState(null),
    [status, setStatus] = useState(""),
    [busy, setBusy] = useState(false);
  const head = (
    <div className="sheet-head">
      <span className="symbol-square">
        <Cpu size={21} />
      </span>
      <div>
        <small>{tr("AGENT PROFILE", "ПРОФІЛЬ АГЕНТА")}</small>
        <h2>{coreRoles[role]?.name() ?? role}</h2>
      </div>
    </div>
  );
  if (!profile) {
    return (
      <section className="profile-sheet">
        {head}
        <p className="form-stack">
          {tr(
            "No profile is published for this role, so its steps stop with profile_missing. The portal edits published profiles only; the first revision comes from olympus-admin.",
            "Для цієї ролі профіль не опубліковано, тому її кроки зупиняються з profile_missing. Портал редагує лише опубліковані профілі; першу ревізію створює olympus-admin.",
          )}
        </p>
      </section>
    );
  }
  const values = draft ?? {
    base: profile.revision,
    model: profile.model,
    effort: profile.effort,
    instructions: profile.instructions,
  };
  const patch = (change) => {
    setDraft({ ...values, ...change });
    setStatus("");
  };
  const { budget, tools } = profile;
  return (
    <section className="profile-sheet">
      {head}
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          if (await save({ ...values, model: values.model.trim() })) {
            setDraft(null);
            setStatus(
              tr(
                "Saved. It applies from the next agent attempt, including running runs.",
                "Збережено. Діє з наступної спроби агента, зокрема в запущених runs.",
              ),
            );
          }
          setBusy(false);
        }}
      >
        <fieldset disabled={!admin} className="form-stack">
          <div className="form-pair">
            <label>
              {t("Модель")}
              <input
                required
                pattern=".*\S.*"
                list={"models-" + role}
                value={values.model}
                onChange={(e) => patch({ model: e.target.value })}
              />
              <datalist id={"models-" + role}>
                {MODELS.map((m) => (
                  <option key={m} value={m} />
                ))}
              </datalist>
            </label>
            <label>
              {tr("Effort", "Зусилля")}
              <select value={values.effort ?? ""} onChange={(e) => patch({ effort: e.target.value || null })}>
                <option value="">{tr("Default", "За замовчуванням")}</option>
                {["low", "medium", "high"].map((level) => (
                  <option key={level} value={level}>
                    {level}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <label>
            {t("Інструкція")}
            <textarea
              rows={8}
              required
              value={values.instructions}
              onChange={(e) => patch({ instructions: e.target.value })}
            />
          </label>
        </fieldset>
        <dl className="form-stack">
          <dt>{tr("Execution runtime", "Виконавець")}</dt>
          <dd>Claude Code · {tr("Revision", "Ревізія")} {profile.revision}</dd>
          <dt>{tr("Tools", "Інструменти")}</dt>
          <dd>{tools.join(", ") || "—"}</dd>
          <dt>{tr("Limits of one step", "Ліміти одного кроку")}</dt>
          <dd>
            {budget.max_turns} {tr("turns", "ходів")} · {Math.round(budget.max_wall_ms / 60000)} {tr("min", "хв")}
            {budget.max_tokens ? ` · ${budget.max_tokens} ${tr("tokens", "токенів")}` : ""}
          </dd>
        </dl>
        <div className="sheet-foot">
          <small role="status">
            {status ||
              tr(
                "Applies from the next agent attempt, including running runs. Tools and limits are not edited here.",
                "Діє з наступної спроби агента, зокрема в запущених runs. Інструменти й ліміти тут не змінюються.",
              )}
          </small>
          {admin && draft && (
            <button type="button" className="btn" onClick={() => setDraft(null)}>
              {tr("Discard changes", "Відкинути зміни")}
            </button>
          )}
          {admin && (
            <button className="btn primary" disabled={!draft} aria-disabled={busy}>
              {tr("Save profile", "Зберегти профіль")}
            </button>
          )}
        </div>
      </form>
    </section>
  );
}
