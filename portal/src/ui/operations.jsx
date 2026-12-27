import { DeploymentSettings } from "../deployment/settings.jsx";
import { deploymentStep, environmentName } from "../deployment/targets.js";
import { execution, displayRunner, operationalProfiles } from "../workflow/runners.js";
import React, { useEffect, useState } from "react";
import {
  Activity,
  Database,
  GitBranch,
  KeyRound,
  Network,
  ScanEye,
  Server,
  Terminal,
} from "lucide-react";
import { t, tr, language } from "./i18n.js";
import { api } from "./panels.jsx";
import { initial, incidentData, triage } from "../operations/incidents.js";
import {
  environmentsFor,
  resourcesFor,
  integrationDefaults,
} from "../operations/operations-data.js";
export function Monitoring({ p, admin, change, busy, enabled = true, route }) {
  const [lastSync, sync] = useState(null),
    [unavailable, setUnavailable] = useState(false),
    [env, F] = useState("all");
  const [signals, Signals] = useState({ groups: [], samples: [] });
  useEffect(() => {
    let alive = true;
    const poll = () =>
      api("telemetry")
        .then((s) => {
          if (alive) {
            Signals(s);
            sync(Date.now());
            setUnavailable(false);
          }
        })
        .catch(() => {
          if (alive) setUnavailable(true);
        });
    poll();
    const timer = setInterval(poll, 3000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);
  const incidents = (p.incidents || initial(p.id)).map((inc, i) => ({
      ...inc,
      count:
        (inc.count || 1) +
        (signals.groups.find((s) => s.project === p.id && s.slot === i)
          ?.count || 0),
    })),
    sel = incidents.find((x) => x.id === route.split("/")[1]);
  const active = incidents.filter((i) => !i.archived),
    envFilter = sel?.env || env;
  const filtered = active.filter(
    (i) => envFilter === "all" || i.env === envFilter,
  );

  const update = (label, fn) =>
    change(
      (d, pr) =>
        fn(
          incidentData(pr).find((x) => x.id === sel?.id),
          d,
          pr,
        ),
      label,
    );
  return (
    <>
      <div className="tools">
        <span
          className={"signal" + (!enabled || unavailable ? " offline" : "")}
        />{" "}
        {tr("Simulated telemetry", "Симуляція телеметрії")}{" "}
        <small role="status">
          {!enabled
            ? tr("Collection paused", "Збір вимкнено")
            : unavailable
              ? tr("Connection unavailable", "Немає зв’язку")
              : lastSync
                ? tr("Synced", "Оновлено") +
                  " " +
                  new Date(lastSync).toLocaleTimeString(language())
                : tr("Connecting…", "Підключення…")}
        </small>
        <label className="check">
          <input
            type="checkbox"
            checked={p.autoTriage !== false}
            disabled={!admin}
            aria-disabled={busy || !admin}
            onChange={(e) =>
              change((_, pr) => {
                pr.autoTriage = e.target.checked;
              }, "Automatic triage changed")
            }
          />
          {tr(
            "Auto-triage recurring incidents",
            "Автоаналіз повторних інцидентів",
          )}
        </label>
        <select
          aria-label={tr("Environment", "Середовище")}
          value={envFilter}
          onChange={(e) => {
            F(e.target.value);
            location.hash = "monitor";
          }}
        >
          <option value="all">
            {tr("All environments", "Усі середовища")}
          </option>
          {environmentsFor(p).map((v) => (
            <option key={v} value={v}>{environmentName(v)}</option>
          ))}
        </select>
      </div>
      <div className="gridcards">
        {environmentsFor(p)
          .filter((e) => envFilter === "all" || envFilter === e)
          .map((e) => (
            <section key={e}>
              <Activity />
              <h2>{e}</h2>
              <p>
                {active.filter((i) => i.env === e).length}{" "}
                {tr("incident groups", "групи інцидентів")}
              </p>
            </section>
          ))}
      </div>
      <section>
        <div className="panelhead">
          <h2>{tr("Incident inbox", "Інциденти")}</h2>
          <small>OTel · demo</small>
        </div>
        {!filtered.length && (
          <p className="empty">
            {tr(
              "No incidents recorded for this environment.",
              "Інцидентів у цьому середовищі ще не зареєстровано.",
            )}
          </p>
        )}
        {filtered.map((i) => (
          <a href={"#monitor/" + i.id} key={i.id} className="row">
            <Server size={16} />
            <span className="grow">
              <small>
                {i.env} / {i.type} / {i.resource}
              </small>
              <b>{i.error}</b>
            </span>
            <small>×{i.count}</small> ↗
          </a>
        ))}
      </section>
      {sel && (
        <section className="pad incident-detail">
          <small>
            {sel.id} · {sel.env} ·{" "}
            {sel.archived ? tr("Archived", "Архів") : sel.severity || "error"}
          </small>
          <h2>{sel.error}</h2>
          <p>
            {sel.namespace ? sel.namespace + "/" : ""}
            {sel.resource} · {sel.metric} = {sel.value} {sel.unit}
          </p>
          <pre>{sel.stack.split(" → ").join("\n  ↳ ")}</pre>
          <small>trace_id {sel.trace}</small>
          <h3>{tr("Captured observations", "Збережені спостереження")}</h3>
          {signals.samples
            .filter(
              (s) => s.project === p.id && s.slot === incidents.indexOf(sel),
            )
            .slice(0, 4)
            .map((s) => (
              <div className="entry" key={s.trace}>
                <small>
                  {new Date(s.time).toLocaleTimeString(language())} ·{" "}
                  {sel.metric} {s.value}
                  {sel.unit} · {s.trace}
                </small>
              </div>
            ))}
          <small>
            {tr("Initial sample", "Початковий зразок")} · {sel.type} /{" "}
            {sel.namespace ? sel.namespace + "/" : ""}
            {sel.resource} · {sel.metric} = {sel.value}
            {sel.unit}
          </small>
          <h3>{tr("Triage agent", "Агент діагностики")}</h3>
          {sel.execution && (
            <small>
              {displayRunner(sel.execution)} · {sel.execution.model}
            </small>
          )}
          {sel.analysis && (
            <p>
              {tr("Hypothesis", "Гіпотеза")} · {sel.analysis}.{" "}
              {sel.verified
                ? tr(
                    "Corroborated with simulated evidence.",
                    "Підтверджено демодоказами.",
                  )
                : tr(
                    "Needs independent evidence.",
                    "Потрібні незалежні докази.",
                  )}
            </p>
          )}
          {sel.verified && (
            <p>
              {tr("Evidence", "Доказ")} · {sel.evidence}
            </p>
          )}
          {admin && !sel.task && !sel.archived && (
            <button
              className="btn primary"
              aria-disabled={busy}
              onClick={() =>
                update("Incident triage", (inc, d, pr) => {
                  triage(inc, d, pr);
                })
              }
            >
              {!sel.analysis
                ? tr("Analyze exception", "Аналізувати виняток")
                : !sel.verified
                  ? tr("Verify hypothesis", "Перевірити гіпотезу")
                  : tr(
                      "Create fix in backlog",
                      "Створити виправлення у беклозі",
                    )}
            </button>
          )}
          {sel.task && <a href={"#task/" + sel.task}>{sel.task} ↗</a>}
        </section>
      )}
    </>
  );
}
export const integrations = [
  "Kubernetes",
  "Infisical",
  "GitHub",
  "OpenTelemetry",
];
export function Cluster({ db, admin, change, busy }) {
  const [service, S] = useState("Kubernetes");
  const [probe, setProbe] = useState("");
  const probeLabels = {
    pending: tr("Checking identity…", "Перевіряємо ідентичність…"),
    unconfigured: tr("Set the Olympus Infisical credentials on the server.", "Задай облікові дані Infisical для Olympus на сервері."),
    authenticated: tr("Identity authenticated. Project and environment permissions are pending verification.", "Ідентичність підтверджено. Права на проєкт і середовище ще треба перевірити."),
    denied: tr("Infisical rejected the identity credentials.", "Infisical відхилив облікові дані."),
    unavailable: tr("Infisical authentication is unavailable.", "Автентифікація Infisical недоступна."),
    "invalid-origin": tr("Use a supported Infisical Cloud endpoint on the server.", "Вкажи підтримуваний endpoint Infisical Cloud на сервері."),
  };
  const conf = {
    ...integrationDefaults[service],
    ...db.connections?.[service],
  };
  const changes = (db.audit || [])
    .filter(
      (e) =>
        e.scope === "cluster" ||
        e.label?.startsWith("Integration configured · "),
    )
    .slice()
    .sort((a, b) => b.time - a.time);
  return (
    <>
      <p>
        {tr(
          "Shared connections for all Helios projects · simulated connections",
          "Спільні підключення для всіх проєктів Helios · симуляція підключень",
        )}
      </p>
      <div className="modegrid">
        {integrations.map((s) => (
          <button key={s} aria-pressed={s === service} onClick={() => S(s)}>
            {s}
          </button>
        ))}
      </div>
      <section className="pad integration-settings">
        <Network />
        <h2>{service}</h2>
        <form
          key={service + JSON.stringify(conf)}
          onSubmit={(e) => {
            e.preventDefault();
            const f = new FormData(e.target);
            change(
              (d) => {
                (d.connections ??= {})[service] = {
                  endpoint: f.get("endpoint"),
                  ref: f.get("ref"),
                  active: f.get("active") === "on",
                };
              },
              "Integration configured · " + service,
              null,
            );
          }}
        >
          <fieldset disabled={!admin}>
            <label>
              {tr("Endpoint or organization", "Endpoint або організація")}
              <input name="endpoint" required defaultValue={conf.endpoint} />
            </label>
            <label>
              {tr("Credential reference", "Посилання на облікові дані")}
              <input
                name="ref"
                required
                pattern="ref://.+"
                defaultValue={conf.ref}
              />
            </label>
            <label className="check">
              <input
                type="checkbox"
                name="active"
                defaultChecked={conf.active !== false}
              />{" "}
              {tr("Enabled", "Увімкнено")}
            </label>
            <button className="btn" aria-disabled={busy}>
              {t("Зберегти")}
            </button>
          </fieldset>
        </form>
        {service === "Infisical" && admin && (
          <div className="tools">
            <button type="button" className="btn" disabled={probe === "pending"} onClick={async () => {
              setProbe("pending");
              try { setProbe((await api("integrations/infisical/check", {})).status); }
              catch { setProbe("unavailable"); }
            }}>{tr("Check Infisical identity", "Перевірити ідентичність Infisical")}</button>
            {probe && <span role="status">{probeLabels[probe]}</span>}
          </div>
        )}

      </section>
      <section>
        <div className="panelhead">
          <h2>{tr("Connection history", "Історія підключень")}</h2>
        </div>
        {changes.length ? (
          changes.map((e) => (
            <div className="entry" key={e.id}>
              <i />
              <span className="grow">
                <b>{e.label}</b>
                <small>{e.actor}</small>
              </span>
              <small>{new Date(e.time).toLocaleString(language())}</small>
            </div>
          ))
        ) : (
          <p className="empty">
            {tr(
              "Connection changes will appear here.",
              "Зміни підключень відображатимуться тут.",
            )}
          </p>
        )}
      </section>
    </>
  );
}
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
export function Provision({ create, close, db, busy }) {
  const [name, N] = useState(""),
    [slug, S] = useState(""),
    [desc, D] = useState(""),
    [error, E] = useState(""),
    [includeStaging, setIncludeStaging] = useState(true);
  const repo =
    slug ||
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "");
  const targets = {
    ...(includeStaging ? { staging: repo + "-staging" } : {}),
    production: repo + "-production",
  };
  return (
    <div className="overlay">
      <form
        className="dialog provision-dialog"
        onSubmit={async (e) => {
          e.preventDefault();
          if (
            !repo ||
            db.projects.some(
              (x) =>
                x.id === repo ||
                x.name.toLowerCase() === name.trim().toLowerCase(),
            )
          )
            return E(
              tr(
                "Choose a unique project and repository name.",
                "Обери унікальну назву проєкту й репозиторію.",
              ),
            );
          const occupied = new Set(
            db.projects.flatMap((pr) =>
              environmentsFor(pr).flatMap((env) => [
                ...resourcesFor(pr, env).map((r) => r.namespace),
                pr.targets?.[env],
                ...(pr.resources || []).filter((r) => r === pr.id + "-" + env),
              ]),
            ),
          );
          if (Object.values(targets).some((ns) => occupied.has(ns)))
            return E(
              tr(
                "A target namespace is already in use. Choose another repository slug.",
                "Цільовий простір імен уже використовується. Обери іншу назву репозиторію.",
              ),
            );
          await create({
            id: repo,
            repository: repo,
            targets,
            name: name.trim(),
            description: desc,
            resources: [
              "github/" + repo,
              "infisical/" + repo,
              ...Object.values(targets),
            ],
          });
        }}
      >
        <div className="panelhead">
          <h2>{t("Новий проєкт")}</h2>
          <button
            type="button"
            className="btn"
            aria-label={tr("Close", "Закрити")}
            onClick={close}
          >
            ×
          </button>
        </div>
        <label>
          {t("Назва")}
          <input
            required
            autoFocus
            value={name}
            onChange={(e) => N(e.target.value)}
          />
        </label>
        <label>
          {tr("Repository slug", "Назва репозиторію")}
          <input
            required
            maxLength={52}
            pattern="(?=.{1,52}$)[a-z0-9]+(-[a-z0-9]+)*"
            value={repo}
            onChange={(e) => S(e.target.value)}
          />
        </label>
        <label>
          {tr("Project goal", "Ціль проєкту")}
          <textarea required value={desc} onChange={(e) => D(e.target.value)} />
        </label>
        <label>
          {tr("Deployment environments", "Середовища розгортання")}
          <select value={includeStaging ? "both" : "production"} onChange={(e) => setIncludeStaging(e.target.value === "both")}>
            <option value="both">{tr("Staging and production", "Staging і production")}</option>
            <option value="production">{tr("Production only", "Лише production")}</option>
          </select>
        </label>
        <div className="provision-preview">
          <h3>{tr("Provisioning preview", "План створення")} · demo</h3>
          <pre>
            {[
              "GitHub → " + repo,
              "Infisical → /" + repo,
              tr("Dedicated namespaces", "Виділені простори імен") +
                " → " +
                Object.values(targets).join(", "),
              tr(
                "Workflow → standard application",
                "Workflow → стандартний застосунок",
              ),
            ].join("\n")}
          </pre>
        </div>
        {error && <p className="error" role="alert">{error}</p>}
        <button
          disabled={integrations
            .slice(0, 3)
            .some((s) => db.connections?.[s]?.active === false)}
          className="btn primary"
          aria-disabled={busy || undefined}
        >
          {tr("Provision demo project", "Створити демопроєкт")}
        </button>
        {integrations
          .slice(0, 3)
          .some((s) => db.connections?.[s]?.active === false) && (
          <p>
            {tr(
              "Enable required cluster integrations first.",
              "Спочатку увімкни необхідні інтеграції.",
            )}
          </p>
        )}
      </form>
    </div>
  );
}
