import "../styles/metrics.css";
import React, { useState } from "react";
import { Coins, Timer, Braces, RotateCcw, ArrowUpRight } from "lucide-react";
import { tr, t, language } from "./i18n.js";
import { execution, displayRunner } from "../workflow/runners.js";

function duration(seconds) {
  return seconds >= 60
    ? Math.round(seconds / 60) + " " + tr("min", "хв")
    : seconds + " " + tr("s", "с");
}
const dollars = (n) => "$" + n.toFixed(3);
const quantity = (n) => n.toLocaleString(language());

function summarize(tasks, cutoff) {
  const roles = new Map(),
    runs = [];
  const total = { cost: 0, tokens: 0, seconds: 0, attempts: 0, retries: 0 };
  for (const task of tasks) {
    const run = {
      task,
      cost: 0,
      tokens: 0,
      seconds: 0,
      attempts: 0,
      retries: 0,
    };
    for (const e of task.log) {
      if (e.time < cutoff || typeof e.cost !== "number") continue;
      const n = task.graph?.find((n) => n.id === e.node),
        profile = task.profiles?.[n?.agent];
      const runner = e.runner
        ? displayRunner(e)
        : profile
          ? displayRunner(execution(profile, n))
          : "—";
      const name = t(profile?.name || n?.name || e.node || "—"),
        key = JSON.stringify([name, runner, e.model]);
      const role = roles.get(key) || {
        name,
        runner,
        model: t(e.model || "—"),
        cost: 0,
        tokens: 0,
        seconds: 0,
        attempts: 0,
        retries: 0,
      };
      roles.set(key, role);
      for (const group of [role, run, total]) {
        group.cost += e.cost;
        group.tokens += e.tokens || 0;
        group.seconds += e.seconds || 0;
        group.attempts++;
        group.retries += Number((e.attempt || 1) > 1);
      }
    }
    if (run.attempts) runs.push(run);
  }
  return {
    total,
    runs: runs.sort((a, b) => b.cost - a.cost),
    roles: [...roles.values()].sort((a, b) => b.cost - a.cost),
  };
}
export function Metrics({ tasks, cards }) {
  const [days, range] = useState(7),
    cutoff = days ? Date.now() - days * 86400000 : 0;
  const { total, runs, roles } = summarize(tasks, cutoff);
  return (
    <>
      <div className="metrics-period">
        <small>
          {tr(
            "Simulated usage · recorded attempts",
            "Симуляція · облік виконаних спроб",
          )}
        </small>
        <select
          value={days}
          aria-label={tr("Reporting period", "Звітний період")}
          onChange={(e) => range(Number(e.target.value))}
        >
          {[
            [1, "Last 24 hours", "Останні 24 години"],
            [7, "Last 7 days", "Останні 7 днів"],
            [0, "All history", "Уся історія"],
          ].map(([value, en, uk]) => (
            <option key={value} value={value}>
              {tr(en, uk)}
            </option>
          ))}
        </select>
      </div>
      {cards([
        [
          tr("Execution cost", "Вартість виконання"),
          dollars(total.cost),
          Coins,
          "mint",
          tr("USD · demo pricing", "USD · демотарифи"),
        ],
        [
          tr("Tokens", "Токени"),
          quantity(total.tokens),
          Braces,
          "purple",
          tr("all recorded models", "усі задіяні моделі"),
        ],
        [
          tr("Worker time", "Час виконавців"),
          duration(total.seconds),
          Timer,
          "blue",
          tr("sum across attempts", "сума за всіма спробами"),
        ],
        [
          tr("Repeat attempts", "Повторні спроби"),
          total.retries,
          RotateCcw,
          "amber",
          tr("retries and rework", "повтори та доопрацювання"),
        ],
      ])}
      {!runs.length ? (
        <section className="pad">
          <p>
            {tr(
              "No completed attempts in this period.",
              "За цей період немає виконаних спроб.",
            )}
          </p>
        </section>
      ) : (
        <>
          <section>
            <div className="panelhead">
              <h2>
                {tr("Spend by role and model", "Витрати за роллю та моделлю")}
              </h2>
            </div>
            <div className="cost-roles">
              {roles.map((r) => (
                <div
                  key={JSON.stringify([r.name, r.runner, r.model])}
                  className="cost-line"
                >
                  <div>
                    <b>{r.name}</b>
                    <small>
                      {r.runner}
                      {r.model !== r.runner ? " · " + r.model : ""}
                    </small>
                  </div>
                  <div className="cost-track">
                    <i
                      style={{
                        width: (100 * r.cost) / (roles[0].cost || 1) + "%",
                      }}
                    />
                  </div>
                  <span>{dollars(r.cost)}</span>
                </div>
              ))}
            </div>
          </section>
          <section>
            <div className="panelhead">
              <h2 id="metric-table-title">{tr("Task execution costs", "Витрати на задачі")}</h2>
              <small>
                {runs.length} {tr("runs", "запусків")}
              </small>
            </div>
            <div
              className="metric-table-wrap"
              role="region"
              aria-labelledby="metric-table-title"
              tabIndex={0}
            >
              <table className="metric-table">
                <thead>
                  <tr>
                    {[
                      tr("Task", "Задача"),
                      tr("Attempts", "Спроби"),
                      tr("Worker time", "Час роботи"),
                      tr("Tokens", "Токени"),
                      "USD",
                    ].map((h) => (
                      <th key={h}>{h}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {runs.map((r) => (
                    <tr key={r.task.id}>
                      <td>
                        <a href={"#task/" + r.task.id}>
                          <small>
                            {r.task.id} <ArrowUpRight size={11} />
                          </small>
                          {t(r.task.title)}
                        </a>
                      </td>
                      <td>{r.attempts}</td>
                      <td>{duration(r.seconds)}</td>
                      <td>{quantity(r.tokens)}</td>
                      <td>{dollars(r.cost)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </section>
        </>
      )}
    </>
  );
}
