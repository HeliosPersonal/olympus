import React from "react";
import { Search } from "lucide-react";
import { t as tx, tr } from "../i18n.js";
import { Tag, TaskRows, labels, taskKey } from "../common.jsx";

export function Board({ p, tasks, query, setQuery, filter, setFilter, open }) {
  const retiredSignals = new Set(
    (p.incidents || []).filter((i) => i.archived).map((i) => i.id),
  );
  const column = (status) => {
    const matches = tasks.filter(
      (t) =>
        t.status === status &&
        (taskKey(t) + " " + tx(t.title)).toLowerCase().includes(query.toLowerCase()),
    );
    const fromPreviousDemo = (t) =>
      status === "backlog" && retiredSignals.has(t.incident) && !t.graph;
    const history = matches.filter(fromPreviousDemo);
    if (!history.length) return <TaskRows tasks={matches} open={open} />;
    return (
      <>
        <TaskRows tasks={matches.filter((t) => !fromPreviousDemo(t))} open={open} />
        <details className="former-signals">
          <summary>
            {tr("Earlier demo incidents", "Інциденти попереднього демо")} ·{" "}
            {history.length}
          </summary>
          <TaskRows tasks={history} open={open} />
        </details>
      </>
    );
  };
  return (
    <>
      <div className="tools">
        <label className="searchbox">
          <Search size={16} aria-hidden="true" />
          <input
            aria-label={tx("Пошук")}
            placeholder={tx("Знайти задачу…")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </label>
        <select
          aria-label={tx("Статус")}
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        >
          <option value="all">{tx("Усі статуси")}</option>
          {Object.keys(labels)
            .slice(0, 5)
            .map((s) => (
              <option key={s} value={s}>
                {tx(labels[s])}
              </option>
            ))}
        </select>
      </div>
      <div className="board">
        {["backlog", "running", "blocked", "approval", "done"]
          .filter((s) => filter === "all" || s === filter)
          .map((s) => (
            <section key={s}>
              <Tag s={s} />
              {column(s)}
            </section>
          ))}
      </div>
    </>
  );
}
