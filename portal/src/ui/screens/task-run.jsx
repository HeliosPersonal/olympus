// The run of a task: graph, block inspector, artifacts, metrics and attempt history.
import React, { useEffect, useState } from "react";
import { t as tx, tr } from "../i18n.js";
import { B, Tag, go, money, time } from "../common.jsx";
import { Graph } from "../graph.jsx";
import { totals } from "../../workflow/engine.js";
import { execution, displayRunner } from "../../workflow/runners.js";

export function TaskRun({ source, actions, admin, busy, task, route, node }) {
  const [auto, Auto] = useState(null);
  const choose = (t, id) => go("task/" + t.id + (id ? "/" + id : ""));
  const selected =
    task.graph?.find((n) => n.id === (route.split("/")[2] || node)) ||
    task.graph?.find((n) =>
      ["question", "failed", "active", "approval"].includes(
        task.steps[n.id].state,
      ),
    ) ||
    task.graph?.[0];
  // The demo's simulation: finishes the active step until something needs a person.
  useEffect(() => {
    if (!auto || task.id !== auto || task.status !== "running") {
      if (auto) Auto(null);
      return;
    }
    const next = task.graph.find((n) => task.steps[n.id].state === "active");
    if (!next) return;
    const timer = setTimeout(
      () => actions.stepAction(task.id, next.id, "finish"),
      1400,
    );
    return () => clearTimeout(timer);
  }, [auto, task]);
  if (!task.graph) {
    // A core task with a run: its graph is on the run graph screen.
    if (source.kind !== "core" || !task.runId) return null;
    return (
      <section>
        <div className="panelhead">
          <h2>{tx("Граф запуску")}</h2>
          <a href={`#poc/${task.project}/run/${task.runId}`}>
            {tr("Open run graph", "Відкрити граф запуску")} ↗
          </a>
        </div>
      </section>
    );
  }
  return (
    <>
      <section>
        <div className="panelhead">
          <h2>{tx("Граф запуску")}</h2>
          <div className="actions">
            <small>
              {tx("Версія")} {task.version}
            </small>
            {source.kind === "demo" && admin && task.status === "running" && (
              <B onClick={() => Auto(auto ? null : task.id)}>
                {tx(
                  auto
                    ? "Призупинити симуляцію"
                    : task.graph.some((n) => n.environment === "staging" || n.id === "stage" && !task.graph.some((step) => step.environment))
                      ? "Автопрогін до staging"
                      : task.graph.some((n) => n.id === "prod")
                        ? tr("Run to production approval", "Прогін до погодження production")
                        : tr("Run deployment pipeline", "Запустити ланцюжок розгортань"),
                )}
              </B>
            )}
          </div>
        </div>
        <Graph
          graph={task.graph}
          selectedId={selected.id}
          steps={task.steps}
          select={(id) => choose(task, id)}
        />
      </section>
      <div className="twocol">
        <section className="pad">
          <small>{tx("ІНСПЕКТОР БЛОКУ")}</small>
          <h2>{tx(selected.name)}</h2>
          <Tag s={task.steps[selected.id].state} />
          <p>
            {tx(task.profiles[selected.agent].name)} ·{" "}
            {displayRunner(
              execution(task.profiles[selected.agent], selected),
            )}{" "}
            ·{" "}
            {tx(
              selected.model || task.profiles[selected.agent].model,
            )}{" "}
            {tx("· Спроба")} {task.steps[selected.id].attempt}
          </p>
          <div className="actions">
            {source.kind === "demo" && admin &&
              {
                active: [
                  ["finish", "Завершити крок"],
                  ["fail", "Симулювати збій"],
                  ["question", "Запитати уточнення"],
                  ...(selected.id === "review"
                    ? [["rework", "Повернути розробнику"]]
                    : []),
                ],
                failed: [["retry", "Відновити спробу"]],
                approval: [["approve", "Погодити production"]],
              }[task.steps[selected.id].state]?.map(([a, l], i) => (
                <B
                  key={a}
                  primary={!i}
                  isPending={busy}
                  onClick={() =>
                    actions.stepAction(task.id, selected.id, a)
                  }
                >
                  {tx(l)}
                </B>
              ))}
          </div>
          {source.kind === "demo" && admin &&
            task.steps[selected.id].state === "question" && (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (busy) return;
                  const text = new FormData(e.target).get("reply");
                  actions.answerStep(task.id, selected.id, text);
                }}
              >
                <label>
                  {" "}
                  {tx("Уточнення критеріїв")}{" "}
                  <input name="reply" required />
                </label>
                <button className="btn" aria-disabled={busy}>
                  {tx("Передати агенту")}
                </button>
              </form>
            )}
          <h3>{tx("Артефакти та checkpoints")}</h3>
          {task.steps[selected.id].files.map((f) => (
            <details key={f.name}>
              <summary>{f.name}</summary>
              <p>{tx(f.text)}</p>
              {f.inputs?.map((input) => {
                const source = task.graph.find((n) =>
                  task.steps[n.id].files.some(
                    (a) => a.name === input,
                  ),
                );
                return (
                  source && (
                    <a
                      key={input}
                      className="chiplink"
                      href={"#task/" + task.id + "/" + source.id}
                    >
                      {input} ↗
                    </a>
                  )
                );
              })}
              <small>
                {" "}
                {tx("Спроба")} {f.attempt}{" "}
                {tx("· Вхідні артефакти:")}{" "}
                {f.inputs?.join(", ") || tx("опис задачі")}
                {f.parent
                  ? " · " + tx("Попередня версія:") + " " + f.parent
                  : ""}
              </small>
            </details>
          ))}
          {!task.steps[selected.id].files.length && (
            <small>
              {" "}
              {tx(
                "Артефакти з’являться після виконання кроку.",
              )}{" "}
            </small>
          )}
        </section>
        <section className="pad">
          <small>{tx("МЕТРИКИ ЗАДАЧІ")}</small>
          <h2>{money(totals(task).cost)}</h2>
          <p>
            {totals(task).tokens} {tx("токенів ·")}{" "}
            {totals(task).seconds} {tx("с роботи")}{" "}
          </p>
          <Usage tasks={[task]} />
        </section>
      </div>
      <section>
        <div className="panelhead">
          <h2>{tx("Історія всіх спроб")}</h2>
        </div>
        <History task={task} />
      </section>
    </>
  );
}
function History({ task: t }) {
  return (
    <div className="list">
      {[...t.log].reverse().map((e) => (
        <a className="entry" key={e.id} href={"#audit/" + t.id + "/" + e.id}>
          <i />
          <span className="grow">
            <b>{tx(e.label)}</b>
            <small>
              {[
                tx(t.graph?.find((n) => n.id === e.node)?.name),
                e.artifact,
                e.runner && displayRunner(e),
                e.model,
                e.tokens != null
                  ? e.tokens + " " + tx("ток.") + " · " + money(e.cost)
                  : "",
              ]
                .filter(Boolean)
                .join(" · ")}
            </small>
          </span>
          <small>{time(e.time)}</small>
        </a>
      ))}
    </div>
  );
}
function Usage({ tasks }) {
  const map = {};
  for (const t of tasks)
    for (const e of t.log.filter((e) => e.model)) {
      const n = t.graph.find((n) => n.id === e.node),
        key =
          tx(t.profiles[n.agent].name) +
          " · " +
          displayRunner(e.runner ? e : execution(t.profiles[n.agent], n)) +
          " · " +
          tx(e.model);
      const a = (map[key] ??= { cost: 0, tokens: 0, seconds: 0 });
      a.cost += e.cost;
      a.tokens += e.tokens;
      a.seconds += e.seconds;
    }
  return (
    <div>
      {Object.entries(map).length === 0 && (
        <p>{tx("Ще немає виконаних спроб.")}</p>
      )}
      {Object.entries(map).map(([key, a]) => (
        <div className="usage" key={key}>
          <b>{key}</b>
          <span>{money(a.cost)}</span>
          <progress
            value={a.tokens}
            max={Math.max(1, ...Object.values(map).map((v) => v.tokens))}
          />
          <small>
            {a.tokens} {tx("ток. ·")} {a.seconds} {tx("с")}{" "}
          </small>
        </div>
      ))}
    </div>
  );
}
