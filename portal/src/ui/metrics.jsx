import "../styles/metrics.css";
import React, { useState } from "react";
import { Coins, Timer, Braces, RotateCcw, ArrowUpRight } from "lucide-react";
import { tr, t, language } from "./i18n.js";
import { execution, displayRunner } from "../workflow/runners.js";
import { summarize as summarizeCore } from "../data/core/metrics.js";
import { taskKey } from "./common.jsx";

function duration(seconds) {
  return seconds >= 60
    ? Math.round(seconds / 60) + " " + tr("min", "хв")
    : seconds + " " + tr("s", "с");
}
const dollars = (n) => "$" + n.toFixed(3);
function runWord(count) {
  const form = new Intl.PluralRules("uk").select(count);
  const uk = { one: "запуск", few: "запуски" }[form] ?? "запусків";
  return tr(count === 1 ? "run" : "runs", uk);
}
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
const PERIODS = [
  [1, "Last 24 hours", "Останні 24 години"],
  [7, "Last 7 days", "Останні 7 днів"],
  [0, "All history", "Уся історія"],
];
/** The Metrics screen: period, cards and the two cost tables, from whatever counted them. */
function Report({ note, days, range, cards, roles, rows }) {
  return (
    <>
      <div className="metrics-period">
        <small>{note}</small>
        <select
          value={days}
          aria-label={tr("Reporting period", "Звітний період")}
          onChange={(e) => range(Number(e.target.value))}
        >
          {PERIODS.map(([value, en, uk]) => (
            <option key={value} value={value}>
              {tr(en, uk)}
            </option>
          ))}
        </select>
      </div>
      {cards}
      {!rows.length ? (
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
                <div key={r.key} className="cost-line">
                  <div>
                    <b>{r.name}</b>
                    <small>{r.detail}</small>
                  </div>
                  <div className="cost-track">
                    <i
                      style={{
                        width: (100 * r.cost) / (roles[0].cost || 1) + "%",
                      }}
                    />
                  </div>
                  <span>{r.usd}</span>
                </div>
              ))}
            </div>
          </section>
          <section>
            <div className="panelhead">
              <h2 id="metric-table-title">{tr("Task execution costs", "Витрати на задачі")}</h2>
              <small>
                {rows.length} {runWord(rows.length)}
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
                  {rows.map((r) => (
                    <tr key={r.key}>
                      <td>
                        {r.href ? (
                          <a href={r.href}>
                            <small>
                              {r.id} <ArrowUpRight size={11} />
                            </small>
                            {r.title}
                          </a>
                        ) : (
                          <>
                            <small>{r.id}</small>
                            {r.title}
                          </>
                        )}
                      </td>
                      <td>{r.attempts}</td>
                      <td>{duration(r.seconds)}</td>
                      <td>{r.tokens}</td>
                      <td>{r.usd}</td>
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
const stats = (cost, costNote, tokens, tokenNote, total, repeatNote) => [
  [tr("Execution cost", "Вартість виконання"), cost, Coins, "mint", costNote],
  [tr("Tokens", "Токени"), tokens, Braces, "purple", tokenNote],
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
    repeatNote,
  ],
];
export function Metrics({ tasks, cards }) {
  const [days, range] = useState(7),
    cutoff = days ? Date.now() - days * 86400000 : 0;
  const { total, runs, roles } = summarize(tasks, cutoff);
  return (
    <Report
      note={tr(
        "Simulated usage · recorded attempts",
        "Симуляція · облік виконаних спроб",
      )}
      days={days}
      range={range}
      cards={cards(
        stats(
          dollars(total.cost),
          tr("USD · demo pricing", "USD · демотарифи"),
          quantity(total.tokens),
          tr("all recorded models", "усі задіяні моделі"),
          total,
          tr("retries and rework", "повтори та доопрацювання"),
        ),
      )}
      roles={roles.map((r) => ({
        key: JSON.stringify([r.name, r.runner, r.model]),
        name: r.name,
        detail: r.runner + (r.model !== r.runner ? " · " + r.model : ""),
        cost: r.cost,
        usd: dollars(r.cost),
      }))}
      rows={runs.map((r) => ({
        key: r.task.id,
        href: "#task/" + r.task.id,
        id: r.task.id,
        title: t(r.task.title),
        attempts: r.attempts,
        seconds: r.seconds,
        tokens: quantity(r.tokens),
        usd: dollars(r.cost),
      }))}
    />
  );
}

/** A sum with what is missing from it: "unknown" when nothing of it was recorded. */
const known = (value, unknown, attempts, format) =>
  unknown && unknown === attempts
    ? tr("unknown", "невідомо")
    : format(value) + (unknown ? " + " + unknown + " " + tr("unknown", "невідомо") : "");
export const unknownCostNote = (n) =>
  tr(
    n + (n === 1 ? " attempt" : " attempts") + " with unknown cost",
    "Спроб з невідомою вартістю: " + n,
  );
export const truncatedNote = () =>
  tr("Only the newest 1000 attempts are counted.", "Враховано лише 1000 найновіших спроб.");
export const roleName = (r) =>
  (r.role ?? tr("unknown role", "невідома роль")) + " · " + (r.model ?? tr("unknown model", "невідома модель"));

/** The same screen on the usage the Olympus core recorded. */
export function CoreMetrics({ usage, tasks, setPeriod, cards }) {
  const [picked, pick] = useState(null);
  const days = picked ?? usage?.chosen ?? 7;
  if (!usage || usage.days !== days) {
    return (
      <section className="pad" role="status">
        <p>{tr("Loading usage…", "Завантаження використання…")}</p>
      </section>
    );
  }
  const { total, roles, runs } = summarizeCore(usage.attempts);
  const sum = (group, value, unknown, format) =>
    known(group[value], group[unknown], group.attempts, format);
  // A card names what is missing below the figure, not in it.
  const only = (value, unknown, format) =>
    total.attempts && total[unknown] === total.attempts ? tr("unknown", "невідомо") : format(total[value]);
  return (
    <Report
      note={usage.truncated ? truncatedNote() : tr("Recorded attempts", "Облік виконаних спроб")}
      days={days}
      range={(value) => {
        pick(value);
        setPeriod(value);
      }}
      cards={cards(
        stats(
          only("cost", "unknownCost", dollars),
          total.unknownCost ? unknownCostNote(total.unknownCost) : tr("USD · API-equivalent estimate", "USD · оцінка за тарифами API"),
          only("tokens", "unknownTokens", quantity),
          total.unknownTokens
            ? tr(total.unknownTokens + " with unknown tokens", "Без даних про токени: " + total.unknownTokens)
            : tr("input and output", "вхідні та вихідні"),
          total,
          // Rework starts a new step, so its first attempt is not counted here.
          tr("retries of a step", "повтори кроку"),
        ),
      )}
      roles={roles.map((r) => ({
        key: r.key,
        name: r.role ?? tr("unknown role", "невідома роль"),
        detail: r.model ?? tr("unknown model", "невідома модель"),
        cost: r.cost,
        usd: sum(r, "cost", "unknownCost", dollars),
      }))}
      rows={runs.map((r) => {
        const task = tasks.find((x) => x.id === r.taskId);
        return {
          key: r.taskId,
          href: task && "#task/" + task.id,
          id: task ? taskKey(task) : r.taskId.slice(0, 8),
          title: task ? task.title : tr("Task not on the board", "Задачі немає на дошці"),
          attempts: r.attempts,
          seconds: r.seconds,
          tokens: sum(r, "tokens", "unknownTokens", quantity),
          usd: sum(r, "cost", "unknownCost", dollars),
        };
      })}
    />
  );
}
