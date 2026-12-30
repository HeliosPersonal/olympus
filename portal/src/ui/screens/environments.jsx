import React, { useState } from "react";
import { GitBranch, Server } from "lucide-react";
import { t, tr, language } from "../i18n.js";
import { DeploymentSettings } from "../../deployment/settings.jsx";
import { deploymentStep, environmentName } from "../../deployment/targets.js";
import { execution, displayRunner, operationalProfiles } from "../../workflow/runners.js";
import { environmentsFor, resourcesFor } from "../../operations/operations-data.js";
export function Environments({ p, tasks, db, route, change, admin, busy }) {
  const [configuring, configure] = useState(false);
  const environments = environmentsFor(p);
  const env = environments.includes(route.split("/")[1])
    ? route.split("/")[1]
    : environments[0];
  const resources = resourcesFor(p, env);
  const namespaces = [
    ...new Set(resources.map((r) => r.namespace).filter(Boolean)),
  ];
  if (!namespaces.length && p.targets?.[env]) namespaces.push(p.targets[env]);
  if (!namespaces.length && p.resources?.includes(p.id + "-" + env))
    namespaces.push(p.id + "-" + env);
  const runs = tasks
    .map((task) => {
      const step = deploymentStep(task.graph, env);
      return { task, step, ev: task.log.findLast((e) => e.node === step) };
    })
    .filter(({task, step}) => task.steps?.[step] && task.steps[step].state !== "waiting")
    .sort((a, b) => (b.ev?.time || 0) - (a.ev?.time || 0));
  return (
    <>
      <div className="envbar">
        <nav
          aria-label={tr("Deployment environments", "Середовища розгортання")}
        >
          {environments.map((e) => (
            <a
              key={e}
              href={"#env/" + e}
              aria-current={e === env ? "page" : undefined}
            >
              {environmentName(e)}
            </a>
          ))}
        </nav>
        <small>{p.name} · Helios K3s</small>
        <button className="btn" aria-expanded={configuring} onClick={() => configure(!configuring)}>
          {tr("Environment settings", "Налаштування середовищ")}
        </button>

      </div>
      {configuring && <DeploymentSettings key={p.id + ":" + p.version} {...{ p, admin, change, busy }} />}
      <div className="env-grid">
        <section>
          <div className="panelhead">
            <h2>{tr("Release history", "Історія релізів")}</h2>
            <small>{runs.length}</small>
          </div>
          {runs.length ? (
            runs.map(({ task, ev, step }) => (
              <a
                className="row"
                key={task.id}
                href={"#task/" + task.id + "/" + step}
              >
                <GitBranch size={16} />
                <span className="grow">
                  <small>
                    {task.id} ·{" "}
                    {task.steps[step].state === "done"
                      ? tr("Released", "Розгорнуто")
                      : task.steps[step].state === "approval"
                        ? tr("Awaiting approval", "Очікує погодження")
                        : t(task.steps[step].state)}
                  </small>
                  <b>{t(task.title)}</b>
                </span>
                {ev && (
                  <small>
                    {new Date(ev.time).toLocaleDateString(language(), {
                      month: "short",
                      day: "numeric",
                    })}
                  </small>
                )}
              </a>
            ))
          ) : (
            <p className="empty">
              {tr(
                "No releases to this environment yet.",
                "До цього середовища ще не було релізів.",
              )}
            </p>
          )}
        </section>
        <section className="pad deployment-summary">
          <Server />
          <h2>{tr("Deployment target", "Ціль розгортання")}</h2>
          <dl className="target-info">
            <dt>{tr("Cluster", "Кластер")}</dt>
            <dd>Helios</dd>
            <dt>{tr("Environment", "Середовище")}</dt>
            <dd>{env}</dd>
            <dt>{tr("Kubernetes namespaces", "Простори імен Kubernetes")}</dt>
            <dd>
              {namespaces.join(", ") ||
                tr("Awaiting inventory", "Очікує на інвентаризацію")}
            </dd>
          </dl>
        </section>
      </div>
      <Inspection
        key={p.id + env}
        {...{ db, p, env, resources, admin, change, busy }}
      />
    </>
  );
}
function Inspection({ db, p, env, resources, admin, change, busy }) {
  const [target, T] = useState(""),
    [cmd, Q] = useState("status"),
    [prompt, Prompt] = useState("");
  const selected =
    resources.find((r) => r.namespace + "/" + r.name === target) ||
    resources[0];
  const jobs = (p.jobs || (p.inspection ? [p.inspection] : [])).filter(
    (job) => job.env === env,
  );
  const blocked =
    db.connections?.Kubernetes?.active === false ||
    (cmd === "secret references" &&
      db.connections?.Infisical?.active === false);
  return (
    <section>
      <div className="panelhead">
        <h2>{tr("Cluster assistant", "Кластерний помічник")}</h2>
        <small>
          {tr(
            "Simulated read-only inspection",
            "Симуляція перевірки з правом читання",
          )}
        </small>
      </div>
      <div className="inspection-body">
        {resources.length > 0 ? (
          <>
            <label>
              {tr("Target resource", "Ресурс для перевірки")}
              <select
                value={selected.namespace + "/" + selected.name}
                onChange={(e) => T(e.target.value)}
              >
                {resources.map((r) => (
                  <option
                    value={r.namespace + "/" + r.name}
                    key={r.namespace + "/" + r.name}
                  >
                    {r.kind} / {r.name} · {r.namespace}
                  </option>
                ))}
              </select>
            </label>
            <div className="fields">
              <label>
                {tr("Investigation request", "Запит на діагностику")}
                <input
                  value={prompt}
                  onChange={(e) => Prompt(e.target.value)}
                  placeholder={tr(
                    "What should the assistant check?",
                    "Що має перевірити помічник?",
                  )}
                />
              </label>
              <label>
                {tr("Inspection", "Перевірка")}
                <select value={cmd} onChange={(e) => Q(e.target.value)}>
                  <option value="status">
                    {tr("Resource status", "Стан ресурсу")}
                  </option>
                  <option value="logs">
                    {tr("Recent logs", "Останні логи")}
                  </option>
                  <option value="secret references">
                    {tr("Secret references", "Посилання на секрети")}
                  </option>
                </select>
              </label>
            </div>
            <div className="dialogfoot">
              {blocked && (
                <small>
                  {tr(
                    "Enable the required connection in cluster settings.",
                    "Увімкни потрібне підключення у налаштуваннях кластера.",
                  )}{" "}
                  <a href="#cluster">↗</a>
                </small>
              )}
              <button
                className="btn"
                disabled={!admin || blocked}
                aria-disabled={busy || !admin || blocked}
                onClick={() =>
                  change((_, pr) => {
                    const job = {
                      execution: execution(
                        pr.profiles.assistant || operationalProfiles.assistant,
                      ),
                      target: selected.name,
                      namespace: selected.namespace,
                      cmd,
                      prompt,
                      env,
                      time: Date.now(),
                      job: crypto.randomUUID().slice(0, 8),
                      result:
                        cmd === "status"
                          ? selected.status
                          : cmd === "logs"
                            ? selected.log
                            : selected.ref ||
                              tr(
                                "No reference for this resource",
                                "Для цього ресурсу немає посилання",
                              ),
                    };
                    pr.inspection = job;
                    (pr.jobs ??= []).unshift(job);
                  }, "MCP inspection · " + selected.name)
                }
              >
                {tr("Run inspection", "Запустити перевірку")}
              </button>
            </div>
          </>
        ) : (
          <p>
            {tr(
              "No workloads reported for this environment.",
              "У цьому середовищі ще не зареєстровано навантажень.",
            )}
          </p>
        )}
        {jobs.map((job) => (
          <details key={job.job} open={job.job === p.inspection?.job}>
            <summary>
              Job {job.job} · {job.namespace || job.env}/{job.target}
            </summary>
            {job.execution && (
              <small>
                {displayRunner(job.execution)} · {job.execution.model}
              </small>
            )}
            <p>{job.prompt}</p>
            <pre>
              {(job.cmd === "secret references"
                ? "infisical.listReferences"
                : job.cmd === "logs"
                  ? "kubernetes.readLogs"
                  : "kubernetes.getResource") +
                " → " +
                job.target +
                "\n" +
                job.result}
            </pre>
          </details>
        ))}
      </div>
    </section>
  );
}
