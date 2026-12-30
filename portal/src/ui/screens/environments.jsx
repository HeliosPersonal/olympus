import React, { useState } from "react";
import { GitBranch, Server } from "lucide-react";
import { t, tr, language } from "../i18n.js";
import { reasonText } from "../names.ts";
import { DeploymentSettings } from "../../deployment/settings.jsx";
import { deploymentStep, environmentName } from "../../deployment/targets.js";
import { execution, displayRunner, operationalProfiles } from "../../workflow/runners.js";
import { environmentsFor, resourcesFor } from "../../operations/operations-data.js";
import { ReleaseTargets } from "./release-targets.jsx";
import "../../styles/environments.css";
export function Environments({ source, ...props }) {
  return source?.kind === "core" ? <Releases {...props} /> : <DemoEnvironments {...props} />;
}
function DemoEnvironments({ p, tasks, db, route, change, admin, busy }) {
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

/** The order a release travels in; other targets follow by name. */
const ORDER = ["staging", "production"];
const rank = (target) => (ORDER.includes(target) ? ORDER.indexOf(target) : ORDER.length);
const byPromotion = (a, b) => rank(a) - rank(b) || a.localeCompare(b);

// What the core's codes mean. A code this list does not know is shown as it is.
const WORDS = {
  collecting: ["Collecting evidence", "Збір доказів"],
  complete: ["Evidence complete", "Докази зібрано"],
  superseded: ["Superseded", "Замінено новішим"],
  missing_build: ["No build evidence yet", "Ще немає доказу збірки"],
  missing_tests: ["No test results yet", "Ще немає результатів тестів"],
  missing_smoke: ["No smoke check yet", "Ще немає smoke-перевірки"],
  missing_pair: ["No Developer and QA pair yet", "Ще немає пари Developer і QA"],
  tests_failed: ["Tests failed", "Тести не пройшли"],
  smoke_failed: ["Smoke check failed", "Smoke-перевірка не пройшла"],
  producer_run_mismatch: ["Evidence comes from different runs", "Докази з різних запусків"],
  stale_evidence: ["Evidence is out of date", "Докази застаріли"],
  target_changed: ["The target changed since verification", "Ціль змінилася після перевірки"],
  observing: ["Observing", "Спостереження триває"],
  healthy: ["Healthy", "Справний"],
  finding: ["Finding", "Виявлено проблему"],
  unknown: ["Unknown", "Невідомо"],
  proposed: ["Rollback proposed", "Запропоновано відкат"],
  blocked: ["Rollback blocked", "Відкат заблоковано"],
  unknown_cause: ["The cause is unknown", "Причина невідома"],
  no_known_good_digest: ["No known good image", "Немає відомого справного образу"],
  compatibility_unknown: ["Compatibility is not stated", "Сумісність не заявлена"],
  incompatible_migration: ["A migration is incompatible", "Несумісна міграція"],
};
const word = (code) => (WORDS[code] ? tr(...WORDS[code]) : code);
const digest = (value) => value.slice(0, "sha256:".length + 12);
const day = (value) => new Date(value).toLocaleDateString(language(), { month: "short", day: "numeric" });
const moment = (value) => new Date(value).toLocaleString(language());
const fromHash = (segment = "") => {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
};

/** The Environments screen on the release records of the core. */
function Releases({ p, tasks, db, route, actions, admin }) {
  const [configuring, configure] = useState(false);
  const releases = db.releases?.projectId === p.id ? db.releases : null;
  if (!releases) {
    // A failed first read is the shell's alert, not an empty project.
    return db.errors?.env ? null : <p className="empty">{tr("Loading releases…", "Завантаження релізів…")}</p>;
  }
  const registered = releases.targets.map((target) => target.target_id);
  const targets = [...new Set([...registered, ...releases.candidates.map((c) => c.target)])].sort(byPromotion);
  const asked = fromHash(route.split("/")[1]);
  const env = targets.includes(asked) ? asked : targets[0];
  const candidates = releases.candidates.filter((c) => c.target === env);
  return (
    <>
      <div className="envbar">
        {targets.length > 0 && (
          <nav aria-label={tr("Deployment environments", "Середовища розгортання")}>
            {targets.map((target) => (
              <a
                key={target}
                href={"#env/" + encodeURIComponent(target)}
                aria-current={target === env ? "page" : undefined}
              >
                {environmentName(target)}
              </a>
            ))}
          </nav>
        )}
        <small>{p.name} · Helios</small>
        <button className="btn" aria-expanded={configuring} onClick={() => configure(!configuring)}>
          {tr("Environment settings", "Налаштування середовищ")}
        </button>
      </div>
      {configuring && (
        <ReleaseTargets key={p.id} projectId={p.id} targets={releases.targets} {...{ actions, admin }} />
      )}
      {env ? (
        <div className="env-grid">
          <ReleaseHistory {...{ candidates, tasks }} />
          <TargetSummary
            env={env}
            target={releases.targets.find((target) => target.target_id === env)}
            candidate={candidates[0]}
            {...releases.newest[env]}
          />
        </div>
      ) : (
        <section className="pad">
          <h2>{tr("No release has reached an environment yet", "Жоден реліз ще не дійшов до середовища")}</h2>
          <p>
            {tr(
              "An environment appears here when the owner registers its release target in the environment settings.",
              "Середовище зʼявиться тут, коли власник зареєструє його ціль релізу в налаштуваннях середовищ.",
            )}
          </p>
        </section>
      )}
      <Assistant />
    </>
  );
}

function ReleaseHistory({ candidates, tasks }) {
  return (
    <section aria-labelledby="release-history">
      <div className="panelhead">
        <h2 id="release-history">{tr("Release history", "Історія релізів")}</h2>
        <small>{candidates.length}</small>
      </div>
      {!candidates.length && (
        <p className="empty">
          {tr(
            "No release candidate has reached this environment yet.",
            "До цього середовища ще не дійшов жоден кандидат релізу.",
          )}
        </p>
      )}
      {candidates.map((c) => {
        const task = tasks.find((t) => t.runId === c.run_id);
        const body = (
          <>
            <GitBranch size={16} />
            <span className="grow">
              <small>
                {task ? task.key : tr("Run ", "Запуск ") + c.run_id.slice(0, 8)} · {word(c.state)}
              </small>
              <b>{task ? task.title : digest(c.image_digest)}</b>
            </span>
            <small>{day(c.created_at)}</small>
          </>
        );
        return task ? (
          <a className="row" key={c.id} href={"#task/" + task.id}>
            {body}
          </a>
        ) : (
          <div className="row" key={c.id}>
            {body}
          </div>
        );
      })}
    </section>
  );
}

function TargetSummary({ env, target, candidate, observation, rollback }) {
  const page = rollback?.approval_page;
  const { tests, verdict } = candidate ?? {};
  return (
    <section className="pad deployment-summary" aria-labelledby="deployment-target">
      <Server />
      <h2 id="deployment-target">{tr("Deployment target", "Ціль розгортання")}</h2>
      <dl className="target-info">
        <dt>{tr("Environment", "Середовище")}</dt>
        <dd>{env}</dd>
        {target && (
          <>
            <dt>{tr("Kubernetes workload", "Навантаження Kubernetes")}</dt>
            <dd>
              {target.namespace}/{target.deployment}
            </dd>
            <dt>{tr("Public host", "Публічний хост")}</dt>
            <dd>{target.public_host}</dd>
          </>
        )}
        {candidate && (
          <>
          <dt>{tr("Newest candidate", "Найновіший кандидат")}</dt>
          <dd>
            <code title={candidate.image_digest}>{digest(candidate.image_digest)}</code>
            {" · "}
            {tr("commit", "коміт")} <code title={candidate.source_sha}>{candidate.source_sha.slice(0, 8)}</code>
          </dd>
          <dt>{tr("Verification", "Перевірка")}</dt>
          <dd>
            {verdict.qualified
              ? tr("Qualified for release", "Готовий до релізу")
              : verdict.reasons.map(word).join(", ")}
          </dd>
          <dt>{tr("Tests", "Тести")}</dt>
          <dd>
            {tests
              ? `${tests.passed} ${tr("passed", "пройшли")} · ${tests.failed} ${tr("failed", "не пройшли")} · ${tests.skipped} ${tr("skipped", "пропущені")}`
              : tr("Not reported", "Не повідомлялося")}
          </dd>
          <dt>{tr("Post-release observation", "Спостереження після релізу")}</dt>
          <dd>
            {observation ? (
              <>
                {word(observation.status)}
                {observation.status_reason && " · " + reasonText(observation.status_reason)}
                <br />
                <small>
                  {observation.closed_at
                    ? tr("Closed ", "Закрито ") + moment(observation.closed_at)
                    : tr("Open until ", "Триває до ") + moment(observation.ends_at)}
                </small>
              </>
            ) : (
              tr("No observation yet", "Спостереження ще немає")
            )}
          </dd>
          <dt>{tr("Rollback", "Відкат")}</dt>
          <dd>
            {rollback ? (
              <>
                {word(rollback.state)}
                {rollback.blocked_reason && " · " + word(rollback.blocked_reason)}
                {/* Only an approval page of this portal is linked. */}
                {page?.startsWith("/#approval/") && (
                  <>
                    {" · "}
                    <a href={page.slice(1)}>{tr("Review rollback", "Переглянути відкат")}</a>
                  </>
                )}
              </>
            ) : (
              tr("None proposed", "Не пропонувався")
            )}
          </dd>
          </>
        )}
      </dl>
    </section>
  );
}

/** The demo's assistant panel, switched off until the core can reach the cluster. */
function Assistant() {
  return (
    <section aria-labelledby="cluster-assistant">
      <div className="panelhead">
        <h2 id="cluster-assistant">{tr("Cluster assistant", "Кластерний помічник")}</h2>
        <small>{tr("Needs cluster access", "Потрібен доступ до кластера")}</small>
      </div>
      <fieldset className="inspection-body" disabled>
        <p>
          {tr(
            "Reads the state, recent logs and secret references of a workload, without changing anything.",
            "Читає стан, останні логи та посилання на секрети навантаження, нічого не змінюючи.",
          )}
        </p>
        <div className="fields">
          <label>
            {tr("Investigation request", "Запит на діагностику")}
            <input placeholder={tr("What should the assistant check?", "Що має перевірити помічник?")} />
          </label>
          <label>
            {tr("Inspection", "Перевірка")}
            <select>
              <option>{tr("Resource status", "Стан ресурсу")}</option>
              <option>{tr("Recent logs", "Останні логи")}</option>
              <option>{tr("Secret references", "Посилання на секрети")}</option>
            </select>
          </label>
        </div>
        <div className="dialogfoot">
          <button className="btn">{tr("Run inspection", "Запустити перевірку")}</button>
        </div>
      </fieldset>
    </section>
  );
}
