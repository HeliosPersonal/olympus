import React, { useEffect, useRef, useState } from "react";
import { ArrowUpRight, Bug, Compass, GitBranch, Globe, Search, Sparkles, X } from "lucide-react";
import { t, tr, language } from "./i18n.js";
// The connections a demo project needs.
export const integrations = ["Kubernetes", "Infisical", "GitHub", "OpenTelemetry"];
export function Language({ update }) {
  return (
    <label className="lang">
      <Globe size={14} aria-hidden="true" />
      <select
        aria-label={tr("Language", "Мова")}
        value={language()}
        onChange={(e) => update(e.target.value)}
      >
        <option value="en">English</option>
        <option value="uk">Українська</option>
      </select>
    </label>
  );
}
export function Dialog({ children, close, label, wide = false }) {
  const ref = useRef(null);
  useEffect(() => {
    const el = ref.current;
    el.showModal();
    el.querySelector("[data-dialog-focus]")?.focus();
    return () => el.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={label}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
      className={"fluxdialog " + (wide ? "wide" : "")}
    >
      <div className="panelhead">
        <h2>{label}</h2>
        <button onClick={close} aria-label={tr("Close", "Закрити")}>
          <X size={18} />
        </button>
      </div>
      {children}
    </dialog>
  );
}
export const modes = [
  ["feature", "Feature", "Фіча", Sparkles],
  ["bug", "Bug fix", "Виправлення", Bug],
  ["research", "Discovery", "Дослідження", Compass],
];
export const modeName = (id) => {
  const m = modes.find((m) => m[0] === id) || modes[0];
  return tr(m[1], m[2]);
};
export const fields = {
  feature: [
    ["Desired outcome", "Очікуваний результат"],
    ["Acceptance criteria", "Критерії приймання"],
  ],
  bug: [
    ["Steps to reproduce", "Кроки відтворення"],
    ["Expected vs. actual result", "Очікуваний та фактичний результат"],
  ],
  research: [
    ["Research question", "Питання дослідження"],
    ["Evidence to deliver", "Необхідні докази"],
  ],
};
export function Switcher({ db, close, select }) {
  const [q, Q] = useState(""),
    [i, I] = useState(0);
  const list = db.tasks.filter((tk) =>
    (
      (tk.key ?? tk.id) +
      " " +
      t(tk.title) +
      " " +
      db.projects.find((p) => p.id === tk.project)?.name
    )
      .toLowerCase()
      .includes(q.toLowerCase()),
  );
  const ref = useRef(null);
  useEffect(() => {
    ref.current?.children[i]?.scrollIntoView({ block: "nearest" });
  }, [i]);
  return (
    <Dialog wide close={close} label={tr("Switch task", "Перемкнути задачу")}>
      <div
        className="dialogbody"
        onKeyDown={(e) => {
          if (["ArrowDown", "ArrowUp"].includes(e.key)) {
            e.preventDefault();
            I(
              Math.max(
                0,
                Math.min(list.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)),
              ),
            );
          } else if (
            e.key === "Enter" &&
            e.target.tagName === "INPUT" &&
            list[i]
          )
            select(list[i]);
        }}
      >
        <label className="searchbox">
          <Search size={16} />
          <input
            data-dialog-focus
            aria-label={tr("Find across projects", "Пошук у проєктах")}
            placeholder={tr(
              "Search by project, title or ID…",
              "Пошук за проєктом, назвою чи ID…",
            )}
            value={q}
            onChange={(e) => {
              Q(e.target.value);
              I(0);
            }}
          />
        </label>
        <div className="results" ref={ref}>
          {list.map((task, j) => (
            <button
              key={task.id}
              className={"row " + (i === j ? "picked" : "")}
              onClick={() => select(task)}
            >
              <GitBranch size={16} />
              <span className="grow">
                <small>
                  <span className="switch-project">
                    {db.projects.find((p) => p.id === task.project).name}
                  </span>
                  <span className="switch-key"> / {task.key ?? task.id}</span>
                </small>
                <b>{t(task.title)}</b>
              </span>
              <ArrowUpRight size={15} />
            </button>
          ))}
          {!list.length && (
            <p>{tr("No matching tasks", "Нічого не знайдено")}</p>
          )}
        </div>
        <small>↑ ↓ · Enter · Esc</small>
      </div>
    </Dialog>
  );
}
