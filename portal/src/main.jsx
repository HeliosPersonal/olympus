import { Metrics } from "./ui/metrics.jsx";
import { Profiles } from "./ui/profiles.jsx";
import { execution, displayRunner, operationalProfiles } from "./workflow/runners.js";
import { reconcile } from "./workflow/reconcile.js";
import { Builder } from "./ui/canvas.jsx";
import { tr, t as tx, language, setLanguage } from "./ui/i18n.js";
import {
  api,
  Account,
  Audit,
  Brief,
  GoogleLogin,
  Language,
  Switcher,
  TaskForm,
} from "./ui/panels.jsx";
import { PocRun } from "./ui/poc-run.tsx";
import { DecisionInbox } from "./ui/decision-inbox.tsx";
import { ApprovalPage } from "./ui/approval.tsx";
import { TelegramAccount } from "./ui/telegram-account.tsx";
import { createClient, getPreferences, savePreferences } from "./api/client.ts";
import { RunGraphPage } from "./ui/run-graph.tsx";
import { CoreShell, inboxItemId } from "./ui/core-shell.jsx";
import { Cluster, Environments, Monitoring, Provision } from "./ui/operations.jsx";
import { environmentsFor } from "./operations/operations-data.js";
import React, { useEffect, useState, useRef } from "react";
import { createRoot } from "react-dom/client";
import { Button } from "@heroui/react";
import {
  Activity,
  Layers3,
  Waypoints,
  Columns3,
  Bot,
  ChartNoAxesCombined,
  Server,
  ShieldCheck,
  ChevronRight,
  ChevronDown,
  Plus,
  GitBranch,
  Play,
  ScanEye,
  FlaskConical,
  Code2,
  ListChecks,
  UploadCloud,
  Check,
  Pause,
  Timer,
  Coins,
  Box,
  Menu,
  X,
  LogOut,
  SlidersHorizontal,
  ArrowUpRight,
  Orbit,
  ArrowRight,
  RotateCcw,
  TriangleAlert,
  Folder,
  Braces,
  Workflow,
  Search,
  Inbox,
  Send,
} from "lucide-react";
import {
  seed,
  start,
  act,
  answer,
  createTask,
  applicationGraph,
  profiles,
  totals,
  validate,
} from "./workflow/engine.js";
import "./styles/style.css";
const labels = {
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
const icons = {
  brief: ListChecks,
  build: Code2,
  test: FlaskConical,
  review: ScanEye,
  stage: UploadCloud,
  prod: ShieldCheck,
};
const nav = [
  ["overview", "Огляд", Activity],
  ["board", "Дошка задач", Columns3],
  ["builder", "Конструктор", Waypoints],
  ["agents", "Агенти", Bot],
  ["metrics", "Метрики", ChartNoAxesCombined],
  ["env", "Середовища", Server],
  ["monitor", "Monitoring", Activity],
  ["audit", "Audit trail", GitBranch],
  ["projects", "Проєкти", Layers3],
  ["cluster", "Cluster settings", Server],
  ["access", "Доступ", ShieldCheck],
  ["inbox", "Inbox", Inbox],
  ["telegram", "Telegram", Send],
  ["poc", "Задачі", Orbit],
];
// The bot speaks the portal's language. Without an Olympus core session this does nothing.
async function saveBotLocale(locale) {
  try {
    const client = createClient();
    await savePreferences(client, { ...(await getPreferences(client)), locale });
  } catch {
    // Errors are ignored: the portal language is already set.
  }
}
const money = (x) => "$" + x.toFixed(3),
  time = (x) =>
    new Date(x).toLocaleTimeString(language(), {
      hour: "2-digit",
      minute: "2-digit",
    }),
  go = (x) => (location.hash = x);
const B = ({ children, onClick, primary = false, ...p }) => (
  <Button
    className={"btn " + (primary ? "primary" : "")}
    onPress={onClick}
    {...p}
  >
    {children}
  </Button>
);
const Tag = ({ s }) => (
  <span className={"tag " + s}>
    <i />
    {tx(labels[s] || s)}
  </span>
);
const key = "genetic-flux.demo.v1";
function read() {
  try {
    return JSON.parse(localStorage.getItem(key)) || seed();
  } catch {
    return seed();
  }
}
function Graph({ graph, steps = {}, select, selectedId }) {
  const levels = {},
    level = (id) =>
      levels[id] ??
      (levels[id] =
        Math.max(-1, ...graph.find((n) => n.id === id).deps.map(level)) + 1);
  graph.forEach((n) => level(n.id));
  const cols = Math.max(...Object.values(levels)) + 1,
    rows = Math.max(
      ...graph.map(
        (n) => graph.filter((m) => level(m.id) === level(n.id)).length,
      ),
    );
  const w = Math.max(790, cols * 180),
    h = Math.max(192, rows * 88),
    pos = {};
  graph.forEach((n) => {
    const peers = graph.filter((m) => level(m.id) === level(n.id));
    pos[n.id] = [
      (w / cols) * (level(n.id) + 0.5),
      h / 2 + (peers.indexOf(n) - (peers.length - 1) / 2) * 84,
    ];
  });
  return (
    <div className="graphscroll">
      <div className="graph" style={{ minWidth: w, height: h }}>
        <svg viewBox={"0 0 " + w + " " + h} preserveAspectRatio="none">
          {graph.flatMap((n) =>
            n.deps.map((d) => {
              const [x, y] = pos[d],
                [a, b] = pos[n.id],
                mid = (x + a) / 2,
                path =
                  "M " +
                  x +
                  " " +
                  y +
                  " C " +
                  mid +
                  " " +
                  y +
                  " " +
                  mid +
                  " " +
                  b +
                  " " +
                  a +
                  " " +
                  b;
              return (
                <g key={d + n.id}>
                  <path d={path} />
                  {["active", "done"].includes(steps[d]?.state) && (
                    <path className="flow" d={path} />
                  )}
                </g>
              );
            }),
          )}
        </svg>
        {graph.map((n) => {
          const I = icons[n.id] || Box,
            s = steps[n.id]?.state || "waiting";
          return (
            <button
              key={n.id}
              style={{
                left: (pos[n.id][0] / w) * 100 + "%",
                top: pos[n.id][1],
              }}
              aria-pressed={selectedId ? n.id === selectedId : undefined}
              title={tx(n.name) + " · " + tx(labels[s])}
              className={"node " + s}
              onClick={() => select(n.id)}
            >
              <I size={17} aria-hidden="true" />
              <span>
                <b>{tx(n.name)}</b>
                <small>{tx(labels[s])}</small>
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
function App() {
  const [db, set] = useState(read),
    [route, R] = useState(location.hash.slice(1) || "overview"),
    [pid, P] = useState(localStorage.getItem("gf.project") || "overflow"),
    [modal, M] = useState(""),
    [msg, E] = useState(""),
    [mobile, Mobile] = useState(false),
    [logged, L] = useState(null),
    [booted, Booted] = useState(false),
    [node, N] = useState(""),
    [query, Q] = useState(""),
    [filter, F] = useState("all");
  const [config, Config] = useState({}),
    [prefs, Prefs] = useState({}),
    [locale, Locale] = useState(language()),
    [busy, Busy] = useState(false);
  const rev = useRef(0),
    saving = useRef(false),
    latest = useRef(db);
  const admin = logged?.role === "admin",
    updateLang = (v) => {
      setLanguage(v);
      Locale(v);
      saveBotLocale(v);
      if (logged) setPrefs({ ...prefs, locale: v });
    };
  const setPrefs = (v) => {
    Prefs(v);
    localStorage.setItem("gf.prefs." + logged.id, JSON.stringify(v));
  };
  async function enter(account) {
    let w = await api("workspace");
    const old = localStorage.getItem(key);
    if (
      w.rev === 0 &&
      old &&
      account.provider === "Demo" &&
      account.role === "admin"
    ) {
      const migrated = JSON.parse(old);
      if (migrated.projects?.length && Array.isArray(migrated.tasks)) {
        const result = await api("workspace", { data: migrated, rev: 0 });
        w = { data: result.data || migrated, rev: result.rev };
        localStorage.removeItem(key);
      }
    }
    latest.current = w.data;
    set(w.data);
    rev.current = w.rev;
    const userPrefs = JSON.parse(
      localStorage.getItem("gf.prefs." + account.id) || "{}",
    );
    Prefs(userPrefs);
    if (userPrefs.locale === "en" || userPrefs.locale === "uk") {
      setLanguage(userPrefs.locale);
      Locale(userPrefs.locale);
    }
    L(account);
    E("");
  }
  async function login(body) {
    try {
      const { account } = await api("login", body);
      await enter(account);
    } catch (e) {
      E(
        e.message === "Invalid sign-in" ? "Перевір логін і пароль." : e.message,
      );
    }
  }
  async function logout() {
    await api("logout", {});
    L(null);
    M("");
    E("");
    Config(await api("session"));
  }
  useEffect(() => {
    api("session")
      .then(async (c) => {
        Config(c);
        if (c.account) await enter(c.account);
      })
      .catch((e) => E(e.message))
      .finally(() => Booted(true));
  }, []);
  useEffect(() => {
    const f = (e) => {
      if (logged && (e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        M((v) => (v === "switch" ? "" : "switch"));
      }
      if (e.key === "Escape") M("");
    };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [logged]);
  useEffect(() => {
    const f = () => {
      R(location.hash.slice(1) || "overview");
      M("");
      E("");
      N("");
      Mobile(false);
    };
    window.addEventListener("hashchange", f);
    return () => window.removeEventListener("hashchange", f);
  }, []);
  const routeTask =
    route.startsWith("task/") || route.startsWith("audit/")
      ? db.tasks.find((x) => x.id === route.split("/")[1])
      : null;
  const [page, scopeId, eventId] = route.split("/");
  const sharedPage = ["projects", "cluster", "access"].includes(page);
  const eventProject =
    page === "audit" &&
    eventId &&
    db.audit?.find((e) => e.id === eventId)?.project;
  const incidentProject =
    page === "monitor" &&
    scopeId &&
    db.projects.find(
      (project) =>
        project.incidents?.some((incident) => incident.id === scopeId) ||
        scopeId.startsWith(project.id + "-SIG-") ||
        scopeId.startsWith(project.id + "-INC-"),
    )?.id;
  const linkedProject = routeTask?.project || eventProject || incidentProject;
  const p =
    db.projects.find((x) => x.id === (linkedProject || pid)) || db.projects[0];
  const tasks = db.tasks.filter((t) => t.project === p.id);
  const retiredSignals = new Set(
    (p.incidents || []).filter((i) => i.archived).map((i) => i.id),
  );
  const boardRows = (status) => {
    const matches = tasks.filter(
      (t) =>
        t.status === status &&
        (t.id + " " + tx(t.title)).toLowerCase().includes(query.toLowerCase()),
    );
    const fromPreviousDemo = (t) =>
      status === "backlog" && retiredSignals.has(t.incident) && !t.graph;
    const history = matches.filter(fromPreviousDemo);
    if (!history.length) return rows(matches);
    return (
      <>
        {rows(matches.filter((t) => !fromPreviousDemo(t)))}
        <details className="former-signals">
          <summary>
            {tr("Earlier demo incidents", "Інциденти попереднього демо")} ·{" "}
            {history.length}
          </summary>
          {rows(history)}
        </details>
      </>
    );
  };
  const task = page === "task" ? routeTask : null;
  const current =
    tasks.find((t) => t.status === "running") || tasks.find((t) => t.graph);
  const sum = tasks.reduce((a, t) => a + totals(t).cost, 0);
  useEffect(() => {
    if (linkedProject && linkedProject !== pid) {
      P(linkedProject);
      localStorage.setItem("gf.project", linkedProject);
    }
  }, [linkedProject, pid]);
  useEffect(() => {
    if (!logged) return;
    let active = true;
    const refresh = async () => {
      if (saving.current) return;
      try {
        const w = await api("workspace");
        if (active && !saving.current && w.rev > rev.current) {
          latest.current = w.data;
          rev.current = w.rev;
          set(w.data);
        }
      } catch {}
    };
    const timer = setInterval(refresh, 3500);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [logged]);
  const change = async (fn, label, auditProject = p.id) => {
    if (!admin || saving.current) return false;
    saving.current = true;
    Busy(true);
    try {
      const before = latest.current,
        d = structuredClone(before),
        pr = d.projects.find((x) => x.id === p.id);
      fn(d, pr);
      for (const task of d.tasks) {
        const prev = before.tasks.find((x) => x.id === task.id);
        for (const ev of task.log.slice(prev?.log.length || 0)) {
          ev.actor ??= logged.name;
          ev.initiator = logged.name;
          ev.from ??= prev?.steps[ev.node]?.state || prev?.status || "new";
          ev.to ??= task.steps[ev.node]?.state || task.status;
        }
      }
      if (label)
        (d.audit ??= []).push({
          id: crypto.randomUUID(),
          time: Date.now(),
          label,
          project: auditProject,
          scope: auditProject ? "project" : "cluster",
          actor: logged.name,
        });
      let payload = d,
        result;
      try {
        result = await api("workspace", { data: payload, rev: rev.current });
      } catch (e) {
        if (!e.message.startsWith("Workspace changed")) throw e;
        const remote = await api("workspace");
        rev.current = remote.rev;
        latest.current = remote.data;
        set(remote.data);
        payload = reconcile(before, d, remote.data);
        result = await api("workspace", { data: payload, rev: remote.rev });
      }
      rev.current = result.rev;
      latest.current = result.data || payload;
      set(latest.current);
      E("");
      return true;
    } catch (e) {
      E(e.message);
      return false;
    } finally {
      saving.current = false;
      Busy(false);
    }
  };
  const switchP = (id, destination = "overview") => {
    P(id);
    localStorage.setItem("gf.project", id);
    N("");
    F("all");
    Q("");
    go(
      destination === "env" && environmentsFor(db.projects.find((item) => item.id === id) || id).includes(scopeId)
        ? "env/" + scopeId
        : destination,
    );
  };
  const open = (t) => go("task/" + t.id),
    edit = (t, fn) =>
      change((d, pr) =>
        fn(
          d.tasks.find((x) => x.id === t.id),
          pr,
        ),
      ),
    choose = (t, id) => {
      go("task/" + t.id + (id ? "/" + id : ""));
    };
  const selected =
    task?.graph?.find((n) => n.id === (route.split("/")[2] || node)) ||
    task?.graph?.find((n) =>
      ["question", "failed", "active", "approval"].includes(
        task.steps[n.id].state,
      ),
    ) ||
    task?.graph?.[0];
  const [auto, Auto] = useState(null);
  useEffect(() => {
    if (
      !auto ||
      !logged ||
      page !== "task" ||
      task?.id !== auto ||
      task.status !== "running"
    ) {
      if (auto) Auto(null);
      return;
    }
    const next = task.graph.find((n) => task.steps[n.id].state === "active");
    if (!next) return;
    const timer = setTimeout(
      () => edit(task, (t) => act(t, next.id, "finish")),
      1400,
    );
    return () => clearTimeout(timer);
  }, [auto, task, page, logged]);
  const title =
    page === "task"
      ? task?.title || "Задачу не знайдено"
      : page === "approval"
        ? tr("Production approval", "Погодження production")
        : nav.find((a) => a[0] === page)?.[1] || "Огляд";
  const rows = (arr) => (
    <div className="list">
      {arr.length === 0 && (
        <p className="empty">{tx("Тут поки немає задач.")}</p>
      )}
      {arr.map((t) => (
        <button className="row" key={t.id} onClick={() => open(t)}>
          <span className={"tile " + t.status}>
            <GitBranch size={16} />
          </span>
          <span className="grow">
            <small>{t.id}</small>
            <b>{tx(t.title)}</b>
          </span>
          <Tag s={t.status} />
          <ChevronRight size={15} />
        </button>
      ))}
    </div>
  );
  const history = (t) => (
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
  function cards(data) {
    return (
      <div className="stats">
        {data.map(([label, val, I, color, sub], i) => (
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
  if (!logged && !booted) return null;
  if (!logged)
    return (
      <main className="login">
        <div className="loginart">
          <div className="kicker">
            <i /> HELIOS WORKSPACE
          </div>
          <h1>
            Olympus
          </h1>
          <p>{tx("Твої проєкти від беклогу до production.")}</p>
          <ol
            className="logintrack"
            aria-label={tr("Workflow stages", "Етапи розробки")}
          >
            {[ListChecks, Code2, ScanEye, UploadCloud].map((Icon, i) => (
              <li key={i}>
                <span className="stage-symbol">
                  <Icon size={20} strokeWidth={1.75} aria-hidden="true" />
                </span>
                <span className="stage-caption">
                  {tx(["Аналіз", "Розробка", "Oracle", "Staging"][i])}
                </span>
              </li>
            ))}
          </ol>
        </div>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const f = new FormData(e.target);
            login({ user: f.get("user"), pass: f.get("pass") });
          }}
        >
          <div className="login-toolbar">
            <span className="symbol-square">
              <ShieldCheck size={21} />
            </span>
            <Language update={updateLang} />
          </div>
          <div className="login-heading">
            <h2>{tx("Вхід до порталу")}</h2>
            <p>{tx("Демонстраційний вхід у Helios")}</p>
          </div>
          {config.clientId && (
            <GoogleLogin
              config={config}
              onToken={(credential) => login({ credential })}
            />
          )}
          {config.demo && (
            <div className="form-stack login-fields">
              <label>
                {" "}
                {tx("Логін")}{" "}
                <input
                  name="user"
                  defaultValue="demo"
                  autoComplete="username"
                  required
                />
              </label>
              <label>
                {" "}
                {tx("Пароль")}{" "}
                <input
                  name="pass"
                  defaultValue="flux-demo"
                  autoComplete="current-password"
                  type="password"
                  required
                />
              </label>

              <button className="btn primary">
                {tx("Увійти")} <ArrowRight size={16} />
              </button>
              <div className="demo-access">
                <small>{tr("Demo access", "Демодоступ")}</small>
                <div>
                  <span>
                    {tr("Admin", "Адмін")} <code>demo</code>
                  </span>
                  <span>
                    {tr("Reader", "Читач")} <code>reader</code>
                  </span>
                </div>
                <div>
                  <span>
                    {tx("Пароль")} <code>flux-demo</code>
                  </span>
                </div>
              </div>
            </div>
          )}
          {msg && (
            <p role="alert" className="error">
              {tx(msg)}
            </p>
          )}
        </form>
      </main>
    );
  return (
    <div
      className="shell"
      data-role={logged.role}
      data-motion={prefs.motion}
      data-density={prefs.density}
    >
      <aside className={mobile ? "shown" : ""}>
        <div className="brand">
          <div className="brandmark">
            <Workflow />
          </div>
          Olympus
          <button
            className="mobile"
            aria-label={tr("Close menu", "Закрити меню")}
            onClick={() => Mobile(false)}
          >
            <X />
          </button>
        </div>
        <label className="workspace">
          <span className="projicon">{p.name[0]}</span>
          <span>
            <small>{tr("ACTIVE PROJECT", "АКТИВНИЙ ПРОЄКТ")}</small>
            <select
              aria-label={tx("Проєкт")}
              value={p.id}
              onChange={(e) =>
                switchP(
                  e.target.value,
                  sharedPage ? "overview" : page === "task" ? "board" : page,
                )
              }
            >
              {db.projects.map((x) => (
                <option key={x.id} value={x.id}>
                  {tx(x.name)}
                </option>
              ))}
            </select>
          </span>
        </label>
        <div className="navgroup">{tr("PROJECT", "ПРОЄКТ")}</div>
        {nav.map(([id, name, I]) => (
          <React.Fragment key={id}>
            {id === "projects" && (
              <div className="navgroup">
                {tr("WORKSPACE", "РОБОЧИЙ ПРОСТІР")}
              </div>
            )}
            <a
              className={
                page === id || (page === "task" && id === "board") ? "sel" : ""
              }
              href={"#" + id}
              aria-current={page === id ? "page" : undefined}
            >
              <I size={17} />
              {tx(name)}
              {id === "board" && <small>{tasks.length}</small>}
            </a>
          </React.Fragment>
        ))}
        <footer>
          <span className="avatar">
            {logged.name
              .split(" ")
              .map((w) => w[0])
              .slice(0, 2)
              .join("")
              .toUpperCase()}
          </span>
          <div>
            <a className="accountlink" href="#access">
              {tx(logged.name)}
            </a>
            <small>{logged.role}</small>
          </div>
          <button title={tx("Вийти")} onClick={logout}>
            <LogOut size={16} />
          </button>
        </footer>
      </aside>
      <main className="main">
        <header>
          <button
            className="mobile"
            aria-label={tr("Menu", "Меню")}
            onClick={() => Mobile(true)}
          >
            <Menu />
          </button>
          <nav
            className="breadcrumbs"
            aria-label={tr("Breadcrumb", "Навігаційний шлях")}
          >
            <a className="crumb-home" href="#projects">
              <Layers3 size={15} aria-hidden="true" />
              {tr("Workspace", "Робочий простір")}
            </a>
            <ChevronRight className="crumb-home-separator" size={13} />
            {!sharedPage && (
              <>
                <a href="#overview" title={p.name}>
                  {p.name}
                </a>
                <ChevronRight size={13} />
              </>
            )}
            <a
              href={page === "task" ? "#board" : "#" + page}
              title={page === "task" ? tx("Дошка задач") : tx(title)}
            >
              {page === "task" ? tx("Дошка задач") : tx(title)}
            </a>
            {task && <small>{task.id}</small>}
          </nav>
          <button
            className="switchbtn"
            aria-label={tr("Switch task", "Перемкнути задачу")}
            title={tr("Switch task", "Перемкнути задачу")}
            onClick={() => M("switch")}
          >
            <Search size={15} />
            <span>{tr("Switch task", "Перемкнути задачу")}</span>
            <kbd>{/Mac/i.test(navigator.platform) ? "⌘ K" : "Ctrl K"}</kbd>
          </button>
          <span className="headright">
            <i /> Demo cluster
          </span>
        </header>
        <div
          className="content"
          key={page + ":" + (sharedPage ? "shared" : p.id)}
        >
          {/* The Tasks screen of the core has its own header. */}
          {page !== "poc" && (
            <>
              <div className="kicker">
                <i /> OLYMPUS <span>/</span>{" "}
                {page === "overview" ? "CONTROL ROOM" : page.toUpperCase()}
              </div>
              <div className="title">
                <h1>{page === "overview" ? tx("Центр керування") : tx(title)}</h1>
                {admin && ["overview", "board"].includes(page) && (
                  <B primary onClick={() => M("task")}>
                    <Plus size={16} /> {tx("Нова задача")}{" "}
                  </B>
                )}
                {admin && page === "projects" && (
                  <B primary onClick={() => M("project")}>
                    <Plus size={16} /> {tx("Новий проєкт")}{" "}
                  </B>
                )}
              </div>
            </>
          )}
          {msg && (
            <div role="alert" className="error">
              {tx(msg)}
            </div>
          )}
          {page === "overview" && (
            <>
              <p className="intro">
                {" "}
                {tx("Розробка, агенти та релізи проєкту")} {p.name}.
              </p>
              {cards([
                [
                  "Активні запуски",
                  tasks.filter((t) => t.status === "running").length,
                  Activity,
                  "purple",
                  "в роботі",
                ],
                [
                  "Потребують уваги",
                  tasks.filter((t) =>
                    ["approval", "blocked"].includes(t.status),
                  ).length,
                  ScanEye,
                  "amber",
                  "збої та погодження",
                ],
                ["Витрати", money(sum), Coins, "mint", "за всі спроби"],
                ["Задачі", tasks.length, Layers3, "blue", "у цьому проєкті"],
              ])}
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
                    <span className="mono">{current.id}</span>
                    <b>{tx(current.title)}</b>
                    <Tag s={current.status} />
                  </div>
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
                </section>
              )}
              <div className="twocol">
                <section>
                  <div className="panelhead">
                    <h2>{tx("Задачі проєкту")}</h2>
                    <a href="#board">{tx("Дошка ↗")}</a>
                  </div>
                  {rows(tasks.slice(0, 4))}
                </section>
                <section>
                  <div className="panelhead">
                    <h2>{tx("Потребують уваги")}</h2>
                    <TriangleAlert size={16} />
                  </div>
                  {rows(
                    tasks.filter((t) =>
                      ["approval", "blocked"].includes(t.status),
                    ),
                  )}
                </section>
              </div>
            </>
          )}
          {page === "projects" && (
            <div className="gridcards project-catalog">
              {db.projects.map((x) => (
                <section key={x.id}>
                  <Folder />
                  <h2>{tx(x.name)}</h2>
                  {x.description && <p>{x.description}</p>}
                  {x.repository && (
                    <div className="repo-line">
                      <GitBranch size={14} />
                      <code>{x.repository}</code>
                    </div>
                  )}
                  {x.delivery && <p>{x.delivery}</p>}
                  {x.resources?.length > 0 && (
                    <div className="project-footprint">
                      <h3>
                        {x.repository && !x.targets
                          ? tr("Repository paths", "Файли та каталоги")
                          : tr("Provisioned resources", "Створені ресурси")}
                      </h3>
                      {x.resources.map((r) => (
                        <code key={r}>{r}</code>
                      ))}
                    </div>
                  )}
                  <p className="catalog-count">
                    {db.tasks.filter((t) => t.project === x.id).length}{" "}
                    {tx("задач · Workflow v")}
                    {x.version}
                  </p>
                  <B onClick={() => switchP(x.id)}>
                    {" "}
                    {tx("Відкрити проєкт")} <ArrowRight size={14} />
                  </B>
                </section>
              ))}
            </div>
          )}
          {page === "board" && (
            <>
              <div className="tools">
                <label className="searchbox">
                  <Search size={16} aria-hidden="true" />
                  <input
                    aria-label={tx("Пошук")}
                    placeholder={tx("Знайти задачу…")}
                    value={query}
                    onChange={(e) => Q(e.target.value)}
                  />
                </label>
                <select
                  aria-label={tx("Статус")}
                  value={filter}
                  onChange={(e) => F(e.target.value)}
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
                      {boardRows(s)}
                    </section>
                  ))}
              </div>
            </>
          )}
          {page === "task" && task && (
            <>
              <div className="tools">
                <span className="mono">{task.id}</span>
                <Tag s={task.status} />
                <span>
                  {tx("Бюджет")} {money(task.budget)}
                </span>
                {admin && (
                  <B onClick={() => M("budget")}>{tx("Змінити ліміт")}</B>
                )}
                <a href={"#audit/" + task.id}>
                  {tr("Trace events", "Аудит подій")} ↗
                </a>
                {task.incident && (
                  <a href={"#monitor/" + task.incident}>{task.incident} ↗</a>
                )}
                {admin && task.status === "backlog" && (
                  <B primary isPending={busy} onClick={() => edit(task, start)}>
                    <Play size={14} /> {tx("Запустити")}{" "}
                  </B>
                )}
              </div>
              <Brief task={task} />
              {task.graph && (
                <>
                  <section>
                    <div className="panelhead">
                      <h2>{tx("Граф запуску")}</h2>
                      <div className="actions">
                        <small>
                          {tx("Версія")} {task.version}
                        </small>
                        {admin && task.status === "running" && (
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
                        {admin &&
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
                                edit(task, (t) => act(t, selected.id, a))
                              }
                            >
                              {tx(l)}
                            </B>
                          ))}
                      </div>
                      {admin &&
                        task.steps[selected.id].state === "question" && (
                          <form
                            onSubmit={(e) => {
                              e.preventDefault();
                              if (busy) return;
                              const text = new FormData(e.target).get("reply");
                              edit(task, (t) => answer(t, selected.id, text));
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
                    {history(task)}
                  </section>
                </>
              )}
            </>
          )}
          {page === "builder" && (
            <Builder
              key={p.id}
              admin={admin}
              p={p}
              busy={busy}
              save={(graph) =>
                change((d, pr) => {
                  validate(graph);
                  pr.graph = graph;
                  pr.version++;
                }, "Workflow published")
              }
            />
          )}
          {page === "agents" && (
            <Profiles
              project={p}
              admin={admin}
              busy={busy}
              save={(id, values) =>
                change((_, pr) => {
                  pr.profiles[id] = {
                    ...(pr.profiles[id] || operationalProfiles[id]),
                    ...values,
                  };
                  pr.version++;
                }, "Agent profile updated · " + id)
              }
            />
          )}
          {page === "inbox" && (
            <DecisionInbox
              key={scopeId ?? "list"}
              itemId={scopeId ? inboxItemId(scopeId) : null}
            />
          )}
          {page === "telegram" && <TelegramAccount />}
          {page === "approval" && (
            <ApprovalPage
              key={route}
              projectId={scopeId}
              runId={eventId}
              nodeKey={route.split("/")[3]}
            />
          )}
          {page === "poc" &&
            (eventId === "run" ? (
              <RunGraphPage
                key={route.split("/")[3]}
                projectId={scopeId}
                runId={route.split("/")[3]}
              />
            ) : (
              <PocRun />
            ))}
          {page === "metrics" && <Metrics tasks={tasks} cards={cards} />}
          {page === "env" && (
            <Environments
              p={p}
              tasks={tasks}
              db={db}
              route={route}
              admin={admin}
              change={change}
              busy={busy}
            />
          )}
          {page === "access" && (
            <Account
              account={logged}
              logout={logout}
              updateLang={updateLang}
              prefs={prefs}
              setPrefs={setPrefs}
            />
          )}
          {page === "cluster" && (
            <Cluster db={db} admin={admin} change={change} busy={busy} />
          )}
          {page === "monitor" && (
            <Monitoring
              route={route}
              p={p}
              admin={admin}
              change={change}
              busy={busy}
              enabled={db.connections?.OpenTelemetry?.active !== false}
            />
          )}
          {page === "audit" && (
            <Audit
              tasks={tasks}
              db={db}
              project={p.id}
              taskId={route.split("/")[1] === "_" ? null : route.split("/")[1]}
              eventId={route.split("/")[2]}
              open={choose}
            />
          )}
        </div>
      </main>
      {modal === "switch" && (
        <Switcher
          db={db}
          close={() => M("")}
          select={(task) => {
            P(task.project);
            localStorage.setItem("gf.project", task.project);
            open(task);
            M("");
          }}
        />
      )}
      {admin && modal === "task" && (
        <TaskForm
          project={p}
          busy={busy}
          close={() => M("")}
          create={async (values) => {
            const task = Object.assign(
              createTask(
                "GF-" + crypto.randomUUID().slice(0, 6),
                values.title,
                p.id,
              ),
              values,
            );
            if (
              await change((d) => {
                task.log.push({
                  id: crypto.randomUUID(),
                  time: Date.now(),
                  label: "Task created",
                  actor: logged.name,
                });
                d.tasks.unshift(task);
              })
            ) {
              M("");
              open(task);
            }
          }}
        />
      )}
      {admin && modal === "project" && (
        <Provision
          db={db}
          busy={busy}
          close={() => M("")}
          create={async (values) => {
            if (
              await change(
                (d) =>
                  d.projects.push({
                    ...values,
                    graph: applicationGraph(values.targets),
                    profiles: structuredClone(profiles),
                    version: 1,
                  }),
                "Provisioned · " + values.id,
                values.id,
              )
            ) {
              switchP(values.id);
              M("");
            }
          }}
        />
      )}
      {admin && modal === "budget" && (
        <div className="overlay">
          <form
            className="dialog"
            onSubmit={async (e) => {
              e.preventDefault();
              const v = new FormData(e.target).get("value").trim();
              if (!v) return;
              const amount = Number(v);
              if (!Number.isFinite(amount) || amount <= 0)
                return E("Потрібен додатний ліміт.");
              if (
                await change((d) => {
                  d.tasks.find((t) => t.id === task.id).budget = amount;
                }, "Budget updated · " + task.id)
              )
                M("");
            }}
          >
            <div className="panelhead">
              <h2>{tx("Ліміт задачі")}</h2>
              <button
                type="button"
                onClick={() => M("")}
                aria-label={tx("Закрити")}
              >
                <X />
              </button>
            </div>
            <label>
              {tx("Бюджет, USD")}
              <input
                autoFocus
                required
                name="value"
                type={modal === "budget" ? "number" : "text"}
                step=".001"
                min=".001"
                defaultValue={modal === "budget" ? task.budget : ""}
              />
            </label>
            {msg && <p>{tx(msg)}</p>}
            <button className="btn primary" aria-disabled={busy}>
              {tx("Зберегти")}
            </button>
          </form>
        </div>
      )}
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
// The core serves the portal without the demo server, so there `/api/session` is a 404.
function Root() {
  const [core, setCore] = useState(null);
  useEffect(() => {
    fetch("/api/session").then(
      (res) => setCore(res.status === 404),
      () => setCore(false),
    );
  }, []);
  if (core === null) return null;
  return core ? <CoreShell onLanguage={saveBotLocale} /> : <App />;
}
createRoot(document.getElementById("root")).render(<Root />);
