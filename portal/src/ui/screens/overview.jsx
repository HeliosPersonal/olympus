import React from "react";
import { Activity, ArrowUpRight, Coins, Layers3, ScanEye, TriangleAlert, Waypoints } from "lucide-react";
import { t as tx } from "../i18n.js";
import { B, Stats, Tag, TaskRows, money, taskKey } from "../common.jsx";
import { Graph } from "../graph.jsx";
import { totals } from "../../workflow/engine.js";

/** What the project spent: the core knows it per task, and knows nothing of some. */
function spend(source, tasks) {
  if (source.kind === "demo") return tasks.reduce((a, t) => a + totals(t).cost, 0);
  const known = tasks.filter((t) => t.cost != null);
  return known.length ? known.reduce((a, t) => a + t.cost, 0) : null;
}

export function Overview({ source, p, tasks, open, choose }) {
  const current =
    tasks.find((t) => t.status === "running") || tasks.find((t) => t.graph);
  const attention = tasks.filter((t) => ["approval", "blocked"].includes(t.status));
  return (
    <>
      <p className="intro">
        {" "}
        {tx("Розробка, агенти та релізи проєкту")} {p.name}.
      </p>
      <Stats
        data={[
          [
            "Активні запуски",
            tasks.filter((t) => t.status === "running").length,
            Activity,
            "purple",
            "в роботі",
          ],
          ["Потребують уваги", attention.length, ScanEye, "amber", "збої та погодження"],
          ["Витрати", money(spend(source, tasks)), Coins, "mint", "за всі спроби"],
          ["Задачі", tasks.length, Layers3, "blue", "у цьому проєкті"],
        ]}
      />
      {current && (
        <section className="pipeline">
          <div className="panelhead">
            <div className="headingicon">
              <Waypoints />
              <div>
                <small>WORKFLOW MONITOR</small>
                <h2>{tx("Потік виконання")}</h2>
              </div>
            </div>
            <B onClick={() => open(current)}>
              {" "}
              {tx("Деталі")} <ArrowUpRight size={14} />
            </B>
          </div>
          <div className="runline">
            <span className="mono">{taskKey(current)}</span>
            <b>{tx(current.title)}</b>
            <Tag s={current.status} />
          </div>
          {current.graph && (
            <>
              <Graph
                graph={current.graph}
                steps={current.steps}
                select={(id) => choose(current, id)}
              />
              <div className="graphfoot">
                <span>
                  <i /> {tx("Події запуску")}{" "}
                </span>
                <span>
                  Workflow v{current.version} · {current.graph.length}{" "}
                  {tx("блоків")}{" "}
                </span>
              </div>
            </>
          )}
        </section>
      )}
      <div className="twocol">
        <section>
          <div className="panelhead">
            <h2>{tx("Задачі проєкту")}</h2>
            <a href="#board">{tx("Дошка ↗")}</a>
          </div>
          <TaskRows tasks={tasks.slice(0, 4)} open={open} />
        </section>
        <section>
          <div className="panelhead">
            <h2>{tx("Потребують уваги")}</h2>
            <TriangleAlert size={16} />
          </div>
          <TaskRows tasks={attention} open={open} />
        </section>
      </div>
    </>
  );
}
