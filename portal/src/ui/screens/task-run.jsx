// The run of a task: graph, block inspector, artifacts, metrics and attempt history.
import React, { useEffect, useState } from "react";
import { t as tx, tr } from "../i18n.js";
import { B, Tag, go, money, time } from "../common.jsx";
import { Graph } from "../graph.jsx";
import { totals } from "../../workflow/engine.js";
import { execution, displayRunner } from "../../workflow/runners.js";
import { unknownCostNote, truncatedNote, roleName } from "../metrics.jsx";
import { summarize } from "../../data/core/metrics.js";
import { actorText, roleLabel, stepName } from "../names.ts";

export function TaskRun({ source, actions, admin, busy, task, route, node, data }) {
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
  const core = source.kind === "core";
  if (!task.graph?.length) {
    return core ? <NoRun task={task} /> : null;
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
            {core && <RunLink task={task} />}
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
          <h2>{stepName(selected.id, tx(selected.name))}</h2>
          <Tag s={task.steps[selected.id].state} />
          {core ? (
            <CoreStep task={task} node={selected} />
          ) : (
            <>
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
            </>
          )}
        </section>
        <section className="pad">
          <small>{tx("МЕТРИКИ ЗАДАЧІ")}</small>
          {core ? (
            <CoreSpend task={task} usage={data?.usage} />
          ) : (
            <>
          <h2>{money(totals(task).cost)}</h2>
          <p>
            {totals(task).tokens} {tx("токенів ·")}{" "}
            {totals(task).seconds} {tx("с роботи")}{" "}
          </p>
          <Usage tasks={[task]} />
            </>
          )}
        </section>
      </div>
      <section>
        <div className="panelhead">
          <h2>{tx("Історія всіх спроб")}</h2>
        </div>
        {core ? <CoreHistory task={task} /> : <History task={task} />}
      </section>
    </>
  );
}
function CoreSpend({ task, usage: recorded }) {
  const usage = task.core?.cost_usage;
  const tokens = [usage?.input_tokens, usage?.output_tokens].filter((n) => n != null);
  return (
    <>
      <h2>{money(task.cost)}</h2>
      {tokens.length > 0 && (
        <p>
          {tokens.reduce((a, n) => a + n, 0)} {tr("tokens", "токенів")}
        </p>
      )}
      {task.cost == null && (
        <p>{tr("The core has no cost for this task yet.", "Ядро ще не має вартості цієї задачі.")}</p>
      )}
      {recorded?.projectId === task.project && recorded.days === 0 && (
        <CoreUsage attempts={recorded.attempts.filter((a) => a.task_id === task.id)} truncated={recorded.truncated} />
      )}
    </>
  );
}
/** The task's recorded attempts by role and model, drawn like the demo's. */
function CoreUsage({ attempts, truncated }) {
  const { roles } = summarize(attempts);
  return (
    <div>
      {truncated && <p>{truncatedNote()}</p>}
      {!roles.length && (
        <p>
          {truncated
            ? tr(
                "None of the newest 1000 attempts belong to this task.",
                "Серед 1000 найновіших спроб немає спроб цієї задачі.",
              )
            : tx("Ще немає виконаних спроб.")}
        </p>
      )}
      {roles.map((r) => (
        <div className="usage" key={r.key}>
          <b>{roleName(r)}</b>
          <span>{r.unknownCost === r.attempts ? tr("unknown", "невідомо") : money(r.cost)}</span>
          <progress value={r.tokens} max={Math.max(1, ...roles.map((v) => v.tokens))} />
          <small>
            {r.unknownTokens === r.attempts ? tr("unknown", "невідомо") : r.tokens} {tx("ток. ·")} {r.seconds} {tx("с")}
            {r.unknownCost > 0 && " · " + unknownCostNote(r.unknownCost)}
          </small>
        </div>
      ))}
    </div>
  );
}
const RunLink = ({ task }) => (
  <a href={`#poc/${task.project}/run/${task.runId}`}>
    {tr("Open run graph", "Відкрити граф запуску")} ↗
  </a>
);
/** A core task whose run is absent or not read: nothing is filled in. */
function NoRun({ task }) {
  return (
    <section>
      <div className="panelhead">
        <h2>{tx("Граф запуску")}</h2>
        {task.runId && <RunLink task={task} />}
      </div>
      <p className="pad">
        {task.runId
          ? tr("The run is not loaded yet.", "Запуск ще не завантажено.")
          : tr(
              "This task has no run yet. The graph, artifacts and history appear after a start.",
              "Ця задача ще не має запуску. Граф, артефакти й історія зʼявляться після старту.",
            )}
      </p>
    </section>
  );
}
function CoreStep({ task, node }) {
  const step = task.steps[node.id];
  return (
    <>
      <p>
        {roleLabel(node.agent)} {tx("· Спроба")} {step.attempt}
      </p>
      {step.state === "approval" && (
        <div className="actions">
          <a className="chiplink" href={`#approval/${task.project}/${task.runId}/${node.id}`}>
            {tr("Open approval", "Відкрити погодження")} ↗
          </a>
        </div>
      )}
      <h3>{tx("Артефакти та checkpoints")}</h3>
      {step.files.map((f) => (
        <p key={f.id}>
          <a className="chiplink" href={f.href} download={f.name}>
            {f.name}
          </a>{" "}
          <small>
            {f.attempt != null && `${tr("Attempt", "Спроба")} ${f.attempt} · `}
            {bytes(f.size)}
          </small>
        </p>
      ))}
      {!step.files.length && <small>{tx("Артефакти з’являться після виконання кроку.")}</small>}
    </>
  );
}
const bytes = (n) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
const ENDED = {
  succeeded: ["succeeded", "успішна"],
  failed: ["failed", "зі збоєм"],
  abandoned: ["abandoned", "покинута"],
  cancelled: ["cancelled", "скасована"],
  suspended: ["suspended", "призупинена"],
};
/** Attempts have no audit entry to open, so these entries are not links. */
function CoreHistory({ task }) {
  if (!task.log.length) return <p className="empty">{tx("Ще немає виконаних спроб.")}</p>;
  return (
    <div className="list">
      {[...task.log].reverse().map((e) => (
        <div className="entry" key={e.id}>
          <i />
          <span className="grow">
            <b>
              {tr("Attempt", "Спроба")} {e.attempt}{" "}
              {e.status ? tr(...(ENDED[e.status] ?? [e.status, e.status])) : tr("started", "почалась")}
            </b>
            <small>
              {stepName(e.node, task.graph.find((n) => n.id === e.node)?.name)} · {actorText(e.actor)}
            </small>
          </span>
          <small>{time(e.time)}</small>
        </div>
      ))}
    </div>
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
