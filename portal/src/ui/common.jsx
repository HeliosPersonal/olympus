// Parts the screens share.
import React from "react";
import { Button } from "@heroui/react";
import { ChevronRight, GitBranch } from "lucide-react";
import { t as tx, language } from "./i18n.js";

export const labels = {
  running: "В роботі",
  blocked: "Зупинено",
  approval: "На погодженні",
  done: "Завершено",
  backlog: "Беклог",
  waiting: "У черзі",
  active: "Виконується",
  failed: "Збій",
  question: "Потрібне уточнення",
};
/** An unknown amount is a dash, never zero. */
export const money = (x) => (x == null ? "—" : "$" + x.toFixed(3));
export const time = (x) =>
  new Date(x).toLocaleTimeString(language(), {
    hour: "2-digit",
    minute: "2-digit",
  });
export const go = (x) => (location.hash = x);
/** What a person calls the task: the core's id is a UUID, its key is not. */
export const taskKey = (task) => task.key ?? task.id;

export const B = ({ children, onClick, primary = false, ...p }) => (
  <Button
    className={"btn " + (primary ? "primary" : "")}
    onPress={onClick}
    {...p}
  >
    {children}
  </Button>
);
export const Tag = ({ s }) => (
  <span className={"tag " + s}>
    <i />
    {tx(labels[s] || s)}
  </span>
);
export function TaskRows({ tasks, open }) {
  return (
    <div className="list">
      {tasks.length === 0 && (
        <p className="empty">{tx("Тут поки немає задач.")}</p>
      )}
      {tasks.map((t) => (
        <button className="row" key={t.id} onClick={() => open(t)}>
          <span className={"tile " + t.status}>
            <GitBranch size={16} />
          </span>
          <span className="grow">
            <small>{taskKey(t)}</small>
            <b>{tx(t.title)}</b>
          </span>
          <Tag s={t.status} />
          <ChevronRight size={15} />
        </button>
      ))}
    </div>
  );
}
export function Stats({ data }) {
  return (
    <div className="stats">
      {data.map(([label, val, I, color, sub]) => (
        <article key={tx(label)} className={"stat " + color}>
          <div>
            <I size={17} aria-hidden="true" />
            <span>{tx(label)}</span>
          </div>
          <strong>{val}</strong>
          <small>{tx(sub)}</small>
        </article>
      ))}
    </div>
  );
}
