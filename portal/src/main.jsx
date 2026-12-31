import { tr, t as tx, language, setLanguage } from "./ui/i18n.js";
import { Language, Switcher } from "./ui/panels.jsx";
import { B, go, taskKey } from "./ui/common.jsx";
import { SignIn } from "./ui/screens/sign-in.jsx";
import { Overview } from "./ui/screens/overview.jsx";
import { Projects } from "./ui/screens/projects.jsx";
import { Board } from "./ui/screens/board.jsx";
import { Task } from "./ui/screens/task.jsx";
import { TaskForm } from "./ui/screens/task-form.jsx";
import { Builder } from "./ui/screens/builder.jsx";
import { Agents } from "./ui/screens/agents.jsx";
import { Metrics } from "./ui/screens/metrics.jsx";
import { Environments } from "./ui/screens/environments.jsx";
import { Monitoring } from "./ui/screens/monitoring.jsx";
import { Audit } from "./ui/screens/audit.jsx";
import { Cluster } from "./ui/screens/cluster.jsx";
import { Provision } from "./ui/screens/provision.jsx";
import { Access } from "./ui/screens/access.jsx";
import { Unavailable } from "./ui/screens/unavailable.jsx";
import { PocRun } from "./ui/poc-run.tsx";
import { DecisionInbox } from "./ui/decision-inbox.tsx";
import { ApprovalPage } from "./ui/approval.tsx";
import { TelegramAccount } from "./ui/telegram-account.tsx";
import { RunGraphPage } from "./ui/run-graph.tsx";
import { detectSource } from "./data/source.js";
import { createClient, getPreferences, savePreferences } from "./api/client.ts";
import { classify } from "./api/outcome.ts";
import { environmentsFor } from "./operations/operations-data.js";
import React, { useEffect, useState, useRef } from "react";
import { createRoot } from "react-dom/client";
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
  Plus,
  GitBranch,
  Menu,
  X,
  LogOut,
  Orbit,
  Workflow,
  Search,
  Inbox,
  Send,
} from "lucide-react";
import "./styles/style.css";
import "./styles/select.css";
const nav = [
  ["overview", "Огляд", Activity],
  ["board", "Дошка задач", Columns3],
  ["poc", "Прийом задач", Orbit],
  ["builder", "Конструктор", Waypoints],
  ["agents", "Агенти", Bot],
  ["metrics", "Метрики", ChartNoAxesCombined],
  ["env", "Середовища", Server],
  ["monitor", "Monitoring", Activity],
  ["audit", "Audit trail", GitBranch],
  ["projects", "Проєкти", Layers3],
  ["cluster", "Cluster settings", Server],
  ["access", "Обліковий запис", ShieldCheck],
  ["inbox", "Inbox", Inbox],
  ["telegram", "Telegram", Send],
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
// A malformed escape stays as typed: the API then answers that there is no such item.
const inboxItemId = (segment) => {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
};
const PAGES = new Set([...nav.map(([id]) => id), "task", "approval"]);
/** Screens that show nothing of the workspace, so a failed load is not theirs. */
const OWN_DATA = new Set(["poc", "inbox", "telegram", "approval"]);
/** What the core loads for: a change of it loads at once, without waiting for the next poll. */
const screenOf = ({ page, id, projectId }) => page + "/" + (id ?? "") + "/" + (projectId ?? "");
const noProject = () => ({
  id: "",
  name: tr("No project", "Немає проєкту"),
  graph: [],
  profiles: {},
  version: 0,
  targets: {},
  incidents: [],
});
function App({ source }) {
  const core = source.kind === "core";
  const [db, set] = useState(() => source.initial()),
    [route, R] = useState(location.hash.slice(1) || "overview"),
    [pid, P] = useState(localStorage.getItem("gf.project") || "overflow"),
    [modal, M] = useState(""),
    [msg, E] = useState(""),
    [mobile, Mobile] = useState(false),
    [logged, L] = useState(null),
    [booted, Booted] = useState(false),
    [sessionState, SessionState] = useState("signedOut"),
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
  // The screen and project the source loads for.
  const view = useRef({ page: "overview", id: null, projectId: pid });
  // The screen whose data is already here.
  const loaded = useRef(null);
  async function enter(account) {
    const asked = view.current;
    const w = await source.load(asked);
    const shown = w.data.projects.find((x) => x.id === asked.projectId) || w.data.projects[0];
    loaded.current = screenOf({ ...asked, projectId: shown?.id });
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
      await enter(await source.login(body));
    } catch (e) {
      E(
        e.message === "Invalid sign-in" ? "Перевір логін і пароль." : e.message,
      );
    }
  }
  function signedOut() {
    L(null);
    M("");
    E("");
    SessionState("signedOut");
  }
  async function refreshSession() {
    const session = await source.session();
    Config(session.config);
    SessionState(session.state);
    return session;
  }
  async function boot() {
    try {
      const session = await refreshSession();
      if (session.error) E(session.error);
      if (session.state === "ready") await enter(session.account);
    } catch (e) {
      if (core) SessionState(classify(e) === "unauthenticated" ? "signedOut" : "error");
      E(core ? "" : e.message);
    }
  }
  async function claim() {
    await source.claim();
    await boot();
  }
  async function logout() {
    try {
      await source.logout();
    } catch {
      return E(tr("Could not sign out.", "Не вдалося вийти."));
    }
    signedOut();
    await refreshSession();
  }
  useEffect(() => {
    boot().finally(() => Booted(true));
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
  const [first, scopeId, eventId, nodeKey] = route.split("/");
  const page = core && !PAGES.has(first) ? "overview" : first;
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
  // The core's Tasks screen and run graph name their project in the address.
  const tasksProject =
    core && page === "poc" && db.projects.some((x) => x.id === scopeId) && scopeId;
  const linkedProject =
    routeTask?.project || eventProject || incidentProject || tasksProject;
  const p =
    db.projects.find((x) => x.id === (linkedProject || pid)) ||
    db.projects[0] ||
    noProject();
  view.current = { page, id: scopeId ?? null, projectId: p.id || pid };
  const tasks = db.tasks.filter((t) => t.project === p.id);
  const task = page === "task" ? routeTask : null;
  useEffect(() => {
    if (linkedProject && linkedProject !== pid) {
      P(linkedProject);
      localStorage.setItem("gf.project", linkedProject);
    }
  }, [linkedProject, pid]);
  const reload = useRef(async () => {});
  // The core loads what the screen shows, so it loads again when the screen changes.
  const screen = core ? screenOf(view.current) : "";
  useEffect(() => {
    if (!logged) return;
    let active = true;
    const refresh = async () => {
      if (saving.current) return;
      try {
        const w = await source.load(view.current);
        if (active && !saving.current && w.rev > rev.current) {
          latest.current = w.data;
          rev.current = w.rev;
          set(w.data);
        }
      } catch (e) {
        if (active && core && classify(e) === "unauthenticated") signedOut();
      }
    };
    reload.current = refresh;
    if (core && loaded.current !== screen) void refresh();
    loaded.current = null;
    const timer = setInterval(refresh, core ? 5000 : 3500);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [logged, screen]);
  const change = async (fn, label, auditProject = p.id) => {
    if (!admin || saving.current || !source.save) return false;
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
      const result = await source.save(before, d, rev.current, (remote) => {
        rev.current = remote.rev;
        latest.current = remote.data;
        set(remote.data);
      });
      rev.current = result.rev;
      latest.current = result.data;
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
    if (core && destination === "poc") return go("poc/" + id);
    go(
      destination === "env" && environmentsFor(db.projects.find((item) => item.id === id) || id).includes(scopeId)
        ? "env/" + scopeId
        : destination,
    );
  };
  const open = (t) => go("task/" + t.id),
    choose = (t, id) => {
      go("task/" + t.id + (id ? "/" + id : ""));
    };
  const actions = logged
    ? source.actions({ change, account: logged, reload: () => reload.current(), fail: E })
    : {};
  const title =
    page === "task"
      ? task?.title || "Задачу не знайдено"
      : page === "approval"
        ? tr("Production approval", "Погодження production")
        : nav.find((a) => a[0] === page)?.[1] || "Огляд";
  if (!logged && !booted) return null;
  if (!logged)
    return (
      <SignIn
        source={source}
        state={sessionState}
        config={config}
        msg={msg}
        login={login}
        claim={claim}
        logout={logout}
        retry={boot}
        updateLang={updateLang}
      />
    );
  const reason = source.unavailable(page);
  const loadError = !OWN_DATA.has(page) && db.errors?.[page];
  const noProjects = !db.projects.length && !loadError && ["overview", "board", "task"].includes(page);
  const screenProps = { source, actions, admin, busy };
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
              title={p.name}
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
            <small>
              {!core ? logged.role : admin ? tr("Owner", "Власник") : tr("Observer", "Спостерігач")}
            </small>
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
                <a className="crumb-project" href="#overview" title={p.name}>
                  {p.name}
                </a>
                <ChevronRight className="crumb-project-separator" size={13} />
              </>
            )}
            <a
              href={page === "task" ? "#board" : "#" + page}
              title={page === "task" ? tx("Дошка задач") : tx(title)}
            >
              {page === "task" ? tx("Дошка задач") : tx(title)}
            </a>
            {task && <small>{taskKey(task)}</small>}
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
            <i /> {core ? "Helios" : "Demo cluster"}
          </span>
          {core && <Language update={updateLang} />}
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
              <div className={page === "task" ? "title long" : "title"}>
                <h1>{page === "overview" ? tx("Центр керування") : tx(title)}</h1>
                {admin && ["overview", "board"].includes(page) && db.projects.length > 0 && (
                  // Without a create action of its own, the source sends the owner to the Tasks screen.
                  <B primary onClick={() => (source.can("createTask") ? M("task") : go("poc/" + p.id))}>
                    <Plus size={16} /> {tx("Нова задача")}{" "}
                  </B>
                )}
                {admin && page === "projects" && source.can("createProject") && (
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
          {loadError && (
            <div role="alert" className="error">
              {tr("Could not load from Olympus core", "Не вдалося завантажити з Olympus core")}: {loadError}{" "}
              <B onClick={() => reload.current()}>{tr("Retry", "Повторити")}</B>
            </div>
          )}
          {reason ? (
            <Unavailable reason={reason} />
          ) : noProjects ? (
            <section className="pad">
              <h2>{tr("No projects yet", "Проєктів поки немає")}</h2>
              <p>
                {tr(
                  "Tasks, runs and releases appear here once a project is registered.",
                  "Задачі, запуски й релізи зʼявляться тут після реєстрації проєкту.",
                )}
              </p>
            </section>
          ) : (
            <>
              {page === "overview" && (
                <Overview {...screenProps} data={db} p={p} tasks={tasks} open={open} choose={choose} />
              )}
              {page === "projects" && (
                <Projects {...screenProps} data={db} switchP={switchP} />
              )}
              {page === "board" && (
                <Board
                  {...screenProps}
                  p={p}
                  tasks={tasks}
                  query={query}
                  setQuery={Q}
                  filter={filter}
                  setFilter={F}
                  open={open}
                />
              )}
              {page === "task" && task && (
                <Task
                  {...screenProps}
                  p={p}
                  data={db}
                  task={task}
                  route={route}
                  node={node}
                  modal={modal}
                  openModal={M}
                  fail={E}
                  msg={msg}
                />
              )}
              {page === "builder" && <Builder key={p.id} {...screenProps} p={p} />}
              {page === "agents" && <Agents {...screenProps} p={p} />}
              {page === "metrics" && (
                <Metrics {...screenProps} data={db} p={p} tasks={tasks} />
              )}
              {page === "env" && (
                <Environments {...screenProps} p={p} tasks={tasks} db={db} route={route} change={change} />
              )}
              {page === "access" && (
                <Access
                  {...screenProps}
                  data={db}
                  account={logged}
                  logout={logout}
                  updateLang={updateLang}
                  prefs={prefs}
                  setPrefs={setPrefs}
                />
              )}
              {page === "cluster" && <Cluster {...screenProps} db={db} change={change} />}
              {page === "monitor" && (
                <Monitoring
                  {...screenProps}
                  data={db}
                  route={route}
                  p={p}
                  change={change}
                  enabled={db.connections?.OpenTelemetry?.active !== false}
                />
              )}
              {page === "audit" && (
                <Audit
                  {...screenProps}
                  tasks={tasks}
                  db={db}
                  project={p.id}
                  taskId={route.split("/")[1] === "_" ? null : route.split("/")[1]}
                  eventId={route.split("/")[2]}
                  open={choose}
                />
              )}
            </>
          )}
          {page === "inbox" && (
            <DecisionInbox
              key={scopeId ?? "list"}
              itemId={scopeId ? inboxItemId(scopeId) : null}
              projects={db.projects}
            />
          )}
          {page === "telegram" && <TelegramAccount />}
          {page === "approval" && (
            <ApprovalPage
              key={route}
              projectId={scopeId}
              runId={eventId}
              nodeKey={nodeKey}
            />
          )}
          {page === "poc" &&
            (eventId === "run" ? (
              <RunGraphPage key={nodeKey} projectId={scopeId} runId={nodeKey} />
            ) : core ? (
              <PocRun projectId={p.id} onProject={(id) => switchP(id, "poc")} />
            ) : (
              <PocRun />
            ))}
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
          source={source}
          create={async (values) => {
            const id = await actions.createTask(p.id, values);
            if (id) {
              M("");
              go("task/" + id);
            }
          }}
        />
      )}
      {admin && modal === "project" && (
        <Provision
          db={db}
          busy={busy}
          close={() => M("")}
          source={source}
          create={async (values) => {
            const id = await actions.createProject(values);
            if (id) {
              switchP(id);
              M("");
            }
          }}
        />
      )}
    </div>
  );
}
function Root() {
  const [source, setSource] = useState(null);
  useEffect(() => {
    detectSource().then(setSource);
  }, []);
  return source && <App source={source} />;
}
createRoot(document.getElementById("root")).render(<Root />);
