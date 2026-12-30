import { Button } from "@heroui/react";
import { Orbit } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ApiError, createClient, sourceRevision } from "../api/client.ts";
import { classify, runBanner } from "../api/outcome.ts";
import { POLL_INTERVAL_MS, backoffMs, isStale, shouldPoll } from "../api/poll.ts";
import {
  type ArtifactView,
  type AttemptView,
  type ProjectSummary,
  type RunDetail,
  type SessionState,
  type StartRunBody,
  type TaskReadView,
} from "../api/types.ts";
import { tr } from "./i18n.js";
import { reasonText, statusWord } from "./names.ts";
import { ProvenanceBanner } from "./provenance-banner.tsx";
import { useRunActions } from "./run-actions.tsx";
import { RunPanel } from "./run-panel.tsx";
import {
  IntakeDetail,
  IntakeMentions,
  hashTarget,
  type IntakeTarget,
  type PendingReply,
} from "./task-free-text.tsx";
import {
  BriefForm,
  CardHead,
  LIVE_RUNS,
  NewTask,
  StateBadge,
  TaskActions,
  TaskList,
  briefComplete,
  useTaskStart,
  useTaskWrites,
  type BriefDraft,
} from "./task-intake.tsx";
import "../styles/poc-run.css";

type Phase = "loading" | "unauthenticated" | "denied" | "error" | "ready";

const LOGIN = "/api/v1/auth/login?return_to=%2F%23poc";
function hashProject(): string | null {
  const [page, id] = location.hash.slice(1).split("/");
  return page === "poc" && id ? id : null;
}

/** What the owner can do next, following what the server accepts in each state. */
function nextStep(task: TaskReadView, runStatus: string | undefined): string {
  switch (task.state) {
    case "draft":
      return briefComplete(task)
        ? tr(
            "Next: choose a priority and press Queue.",
            "Далі: виберіть пріоритет і натисніть «У чергу».",
          )
        : tr(
            "Next: write the brief below (expected result and at least one acceptance criterion), save it, then press Queue.",
            "Далі: заповніть опис нижче (очікуваний результат і хоча б один критерій приймання), збережіть його й натисніть «У чергу».",
          );
    case "backlog":
      return task.queueable
        ? tr(
            "Next: press Start run. To change the priority first, pick another and press Queue.",
            "Далі: натисніть «Запустити». Щоб спершу змінити пріоритет, виберіть інший і натисніть «У чергу».",
          )
        : tr(
            "Next: press Start run to try again; the last run was cancelled.",
            "Далі: натисніть «Запустити», щоб спробувати ще раз: попередній запуск скасовано.",
          );
    case "running":
      return tr(
        "A run is in progress. Follow its steps below, or cancel the run to stop it.",
        "Запуск триває. Стежте за кроками нижче або скасуйте запуск, щоб зупинити його.",
      );
    case "blocked":
      return runStatus === "failed"
        ? tr(
            "The last run failed. Rerun a failed step below, or start a new run.",
            "Останній запуск невдалий. Перезапустіть крок нижче або почніть новий запуск.",
          )
        : tr(
            "The run is blocked; the reason is shown below. Rerun a step if offered, or cancel the run.",
            "Запуск заблоковано, причину показано нижче. Перезапустіть крок, якщо це можливо, або скасуйте запуск.",
          );
    case "ready_for_release":
      return tr(
        "Waiting for your production approval. Open it from the Inbox.",
        "Чекає на ваше погодження релізу. Відкрийте його у «Вхідних».",
      );
    case "done":
      return tr("Done. Nothing else is required.", "Виконано. Більше нічого не потрібно.");
    default:
      return tr(
        "This task is cancelled and cannot be started. Create a new task instead.",
        "Задачу скасовано, запустити її не можна. Створіть нову.",
      );
  }
}

/** The shell's project, when the shell has a project switcher of its own over the same projects. */
type Props = { projectId?: string; onProject?: (id: string) => void };

export function PocRun({ projectId: shellProject, onProject }: Props = {}) {
  const client = useMemo(() => createClient(), []);
  const [phase, setPhase] = useState<Phase>("loading");
  const [session, setSession] = useState<SessionState | null>(null);
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [projectId, setProjectId] = useState<string | null>(null);
  const [tasks, setTasks] = useState<TaskReadView[]>([]);
  const [taskId, setTaskId] = useState<string | null>(null);
  const [runId, setRunId] = useState<string | null>(null);
  const [detail, setDetail] = useState<RunDetail | null>(null);
  const [attempts, setAttempts] = useState<AttemptView[]>([]);
  const [artifacts, setArtifacts] = useState<ArtifactView[]>([]);
  const [failures, setFailures] = useState(0);
  const [lastOkAt, setLastOkAt] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [staleRevision, setStaleRevision] = useState(false);
  const [startError, setStartError] = useState(false);
  const [starting, setStarting] = useState(false);
  const pendingStarts = useRef(new Map<string, { key: string; body: StartRunBody }>());
  // The task and thread an address or a new free-text draft asks to show.
  const [target, setTarget] = useState(hashTarget);
  const [focusTask, setFocusTask] = useState(() => hashTarget()?.task ?? null);
  const [replies, setReplies] = useState<Record<string, string>>({});
  const replyKeys = useRef(new Map<string, PendingReply>());
  const [analysis, setAnalysis] = useState(0);
  // Unsent brief input by task, so it survives a look at another task.
  const [briefs, setBriefs] = useState<Record<string, BriefDraft | null>>({});
  const detailRef = useRef<HTMLDivElement>(null);
  const openTarget = useCallback((wanted: IntakeTarget | null = hashTarget()) => {
    setTarget(wanted);
    if (!wanted) return;
    setTaskId(wanted.task);
    setFocusTask(wanted.task);
  }, []);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const fail = useCallback((err: unknown) => {
    const outcome = classify(err);
    setPhase(outcome === "unauthenticated" ? "unauthenticated" : outcome === "denied" ? "denied" : "error");
  }, []);

  const load = useCallback(
    async (wanted?: string | null) => {
      setPhase("loading");
      setStaleRevision(false);
      setStartError(false);
      try {
        const member = await client.session();
        const list = await client.listProjects();
        const known = list.some((p) => p.id === shellProject) ? shellProject : undefined;
        const project = wanted ?? hashProject() ?? known ?? list[0]?.id ?? null;
        if (project === null) {
          if (!alive.current) return;
          setSession(member);
          setProjects(list);
          setProjectId(null);
          setTasks([]);
          setPhase("ready");
          return;
        }
        const found = await client.listTasks(project);
        if (!alive.current) return;
        setSession(member);
        setProjects(list);
        setProjectId(project);
        setTasks(found);
        setTaskId((current) => {
          const linked = hashTarget();
          const wanted = linked?.project === project ? linked.task : current;
          return found.some((t) => t.id === wanted) ? wanted : (found[0]?.id ?? null);
        });
        setPhase("ready");
      } catch (err) {
        if (alive.current) fail(err);
      }
    },
    [client, fail],
  );

  useEffect(() => {
    void load();
  }, [load]);

  const currentProject = useRef<string | null>(null);
  currentProject.current = projectId;
  useEffect(() => {
    const onHash = () => {
      const wanted = hashProject();
      if (!wanted) return;
      openTarget();
      if (wanted !== currentProject.current) void load(wanted);
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [load, openTarget]);

  const refreshTasks = useCallback(
    async (project: string, selected?: string) => {
      try {
        const found = await client.listTasks(project);
        if (!alive.current || currentProject.current !== project) return;
        setTasks(found);
        setTaskId((current) => {
          const wanted = selected ?? current;
          return found.some((t) => t.id === wanted) ? wanted : (found[0]?.id ?? null);
        });
      } catch (err) {
        // The list on the screen stays when the API cannot answer; only lost access replaces it.
        const outcome = classify(err);
        if (alive.current && (outcome === "unauthenticated" || outcome === "denied")) fail(err);
      }
    },
    [client, fail],
  );

  const task = tasks.find((t) => t.id === taskId) ?? null;
  const latestRunId = task?.latest_run?.id ?? null;
  useEffect(() => {
    setRunId(latestRunId);
    setDetail(null);
    setAttempts([]);
    setArtifacts([]);
    setFailures(0);
    setLastOkAt(null);
  }, [latestRunId, taskId]);

  const status = detail?.run.status ?? null;
  // Bumped after a run action: the run is read at once, also when polling had stopped, and an
  // earlier poll cannot overwrite what the action changed.
  const [pollEpoch, setPollEpoch] = useState(0);
  useEffect(() => {
    if (!projectId || !runId) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let misses = 0;
    const poll = async () => {
      try {
        const [d, a, f] = await Promise.all([
          client.getRun(projectId, runId),
          client.listAttempts(projectId, runId),
          client.listArtifacts(projectId, runId),
        ]);
        if (stopped) return;
        misses = 0;
        setDetail(d);
        setAttempts(a);
        setArtifacts(f);
        setFailures(0);
        setLastOkAt(Date.now());
        if (!shouldPoll(d.run.status)) return;
      } catch (err) {
        if (stopped) return;
        const outcome = classify(err);
        if (outcome === "unauthenticated" || outcome === "denied") return fail(err);
        misses += 1;
        setFailures(misses);
      }
      timer = setTimeout(poll, misses > 0 ? backoffMs(misses) : POLL_INTERVAL_MS);
    };
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [client, projectId, runId, pollEpoch, fail]);

  useEffect(() => {
    if (lastOkAt === null) return;
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [lastOkAt === null]);

  const observer = session?.state === "member" && session.member.role === "observer";
  const linkedThread = target && target.project === projectId && target.task === taskId ? target.thread : null;

  async function reloadRun() {
    setPollEpoch((epoch) => epoch + 1);
    if (projectId) await refreshTasks(projectId);
  }
  const actions = useRunActions(runId, observer, reloadRun);
  // The polled run is newer than the task list's copy of it.
  const latestStatus = detail && detail.run.id === latestRunId ? detail.run.status : task?.latest_run?.status;

  async function start() {
    if (!task || !projectId || observer || starting) return;
    setStarting(true);
    setStartError(false);
    const attempt = `${projectId}:${task.id}:${task.revision}`;
    try {
      let pending = pendingStarts.current.get(attempt);
      if (!pending) {
        const revision = await sourceRevision(client, projectId);
        pending = {
          key: crypto.randomUUID(),
          body: {
            task_id: task.id,
            expected_task_revision: task.revision,
            workflow_key: "default",
            source_revision: revision,
            role_policy: { schema_version: 1, roles: {} },
            budget: { schema_version: 1, max_wall_clock_ms: 7200000, max_attempts_per_step: 3, max_cost_usd_micros: null },
            route: { schema_version: 1, kind: "production_only", targets: ["production"] },
          },
        };
      }
      pendingStarts.current.set(attempt, pending);
      const result = await client.startRun(projectId, pending.body, pending.key);
      pendingStarts.current.delete(attempt);
      if (!alive.current) return;
      const fresh = await client.listTasks(projectId);
      if (!alive.current) return;
      setTasks(fresh);
      setRunId(result.run.id);
    } catch (err) {
      if (!alive.current) return;
      if (err instanceof ApiError) pendingStarts.current.delete(attempt);
      const outcome = classify(err);
      if (outcome === "stale") setStaleRevision(true);
      else if (outcome === "unauthenticated" || outcome === "denied") fail(err);
      else setStartError(true);
    } finally {
      if (alive.current) setStarting(false);
    }
  }

  const writes = useTaskWrites(observer, (selected) => {
    if (projectId) void refreshTasks(projectId, selected);
  });
  const startTask = useTaskStart(client);
  // A live run and a cancelled task refuse a new run; a queued task starts through its own route.
  const startable = !!task && task.state !== "cancelled" && !LIVE_RUNS.has(latestStatus ?? "");
  const startQueued = task?.state === "backlog";

  function select(id: string) {
    setTaskId(id);
    setFocusTask(null);
    writes.clearError();
    setStartError(false);
    setStaleRevision(false);
    // On a narrow screen the details are below the list.
    if (window.matchMedia("(max-width: 1099px)").matches) {
      requestAnimationFrame(() => detailRef.current?.scrollIntoView({ block: "start" }));
    }
  }

  const title = <h2 id="poc-title">{tr("Tasks", "Задачі")}</h2>;
  let body;
  if (phase === "loading") {
    body = (
      <div role="status" aria-busy="true">
        {tr("Loading from Olympus core", "Завантаження з Olympus core")}
        <div className="poc-skeleton" />
        <div className="poc-skeleton" />
      </div>
    );
  } else if (phase === "unauthenticated") {
    body = (
      <div className="poc-panel poc-panel-stack">
        <p>{tr("Sign in to Olympus core", "Увійдіть в Olympus core")}</p>
        <a className="btn primary" href={LOGIN}>
          {tr("Sign in", "Sign in")}
        </a>
      </div>
    );
  } else if (phase === "denied") {
    body = <div role="alert">{tr("Access denied", "Доступ заборонено")}</div>;
  } else if (phase === "error") {
    body = (
      <div className="poc-row">
        <div role="alert">{tr("Olympus core error", "Помилка Olympus core")}</div>
        <Button className="btn" onPress={() => void load(projectId)}>
          {tr("Retry", "Повторити")}
        </Button>
      </div>
    );
  } else {
    const banner = detail ? runBanner(detail.run) : null;
    const stale = isStale(lastOkAt, now);
    body = (
      <>
        <div className="tasks-head">
          <p className="hint">
            {tr(
              "Add a task, fill in its brief, queue it, then start it. Nothing runs until you start the task.",
              "Додайте задачу, заповніть її опис, поставте в чергу й запустіть. Нічого не запускається, доки ви не почнете задачу.",
            )}
          </p>
          {projects.length === 1 && (
            <div className="tasks-project">
              <p className="poc-project">
                <span className="poc-muted">{tr("Project", "Проєкт")}: </span>
                <strong>{projects[0].name}</strong>
              </p>
              <p className="hint">
                {tr("Add projects on the Projects screen.", "Проєкти додаються на екрані «Проєкти».")}
              </p>
            </div>
          )}
          {projects.length > 1 && (
            <label className="poc-project">
              <span className="poc-muted">{tr("Project", "Проєкт")}</span>
              <select
                value={projectId ?? ""}
                onChange={(e) => {
                  if (onProject) return onProject(e.target.value);
                  setProjectId(e.target.value);
                  void load(e.target.value);
                }}
              >
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>
        {observer && (
          <p className="hint warn">
            {tr(
              "Read-only access: observers cannot start runs or change tasks.",
              "Лише читання: спостерігачі не можуть запускати чи змінювати задачі.",
            )}
          </p>
        )}
        {projectId && !observer && (
          <IntakeMentions
            key={`mentions-${projectId}`}
            client={client}
            projectId={projectId}
            tasks={tasks}
            openThread={linkedThread}
            changes={analysis}
            onOpen={openTarget}
          />
        )}
        {projectId && (
          <div className="tasks-layout">
            <div className="tasks-main">
              <NewTask
                key={`new-${projectId}`}
                client={client}
                projectId={projectId}
                observer={observer}
                writes={writes}
                onSubmitted={setFocusTask}
              />
              <TaskList
                key={`list-${projectId}`}
                client={client}
                projectId={projectId}
                writes={writes}
                changes={[tasks, status]}
                selected={taskId}
                onSelect={select}
              >
                {tasks
                  .filter((t) => t.id !== taskId && t.latest_run?.status === "blocked")
                  .map((t) => (
                    <div role="alert" key={t.id}>
                      {tr("Run blocked", "Запуск заблоковано")}: {reasonText(t.latest_run?.status_reason ?? "unknown")} (
                      {t.task_key})
                    </div>
                  ))}
              </TaskList>
            </div>
            <div className="tasks-detail" role="region" aria-label={tr("Task details", "Деталі задачі")} ref={detailRef}>
              {!task && (
                <div className="poc-panel">
                  <p className="tasks-empty">
                    {tr(
                      "Add a task or pick one from the list to see what to do next.",
                      "Додайте задачу або виберіть її у списку, щоб побачити, що робити далі.",
                    )}
                  </p>
                </div>
              )}
              {task && (
                <div className="poc-panel poc-panel-stack">
                  <CardHead icon={<Orbit />} title={`${task.task_key} ${task.title}`}>
                    <StateBadge state={task.state} />
                  </CardHead>
                  <p className="poc-muted tasks-meta">
                    <span>
                      {tr("Priority", "Пріоритет")} {task.priority}
                    </span>
                    <span>
                      {tr("revision", "ревізія")} {task.revision}
                    </span>
                    <span>
                      {tr("latest run", "останній запуск")}: {latestStatus ? statusWord(latestStatus) : tr("none", "немає")}
                    </span>
                  </p>
                  <div className="tasks-inset tasks-next">
                    <p>{nextStep(task, latestStatus)}</p>
                    {task.state === "ready_for_release" && (
                      <a className="btn" href="#inbox">
                        {tr("Open Inbox", "Відкрити «Вхідні»")}
                      </a>
                    )}
                    {startable && !startQueued && (
                      <p className="hint">
                        {task.state === "draft"
                          ? tr(
                              "Optional: Start run begins now, without queueing, with the task as it is saved.",
                              "Необов’язково: «Запустити» почне одразу, без черги, із задачею в збереженому вигляді.",
                            )
                          : tr("Start run begins another run of this task.", "«Запустити» почне ще один запуск цієї задачі.")}
                      </p>
                    )}
                  </div>
                  {task.queueable && (task.state === "draft" || task.state === "backlog") && (
                    <BriefForm
                      key={`brief-${task.id}`}
                      task={task}
                      observer={observer}
                      busy={writes.busy}
                      draft={briefs[task.id] ?? null}
                      onDraft={(draft) => setBriefs((all) => ({ ...all, [task.id]: draft }))}
                      onSave={(brief, revision) =>
                        void writes.write("detail", async () => {
                          const body = { expected_revision: revision, title: task.title, brief };
                          return (await client.editTask(projectId, task.id, body)).id;
                        })
                      }
                    />
                  )}
                  <TaskActions
                    key={`actions-${task.id}`}
                    client={client}
                    projectId={task.project_id}
                    task={task}
                    observer={observer}
                    writes={writes}
                    runStatus={latestStatus}
                  >
                    {startable && (
                      <Button
                        className={startQueued ? "btn primary" : "btn"}
                        aria-disabled={observer || (startQueued && writes.busy) ? "true" : undefined}
                        onPress={() =>
                          startQueued && projectId
                            ? void writes.write("detail", () => startTask(projectId, task))
                            : void start()
                        }
                      >
                        {tr("Start run", "Запустити")}
                      </Button>
                    )}
                  </TaskActions>
                  {writes.alert("detail")}
                  {staleRevision && (
                    <div className="poc-row">
                      <div role="alert">{tr("Task changed since it was loaded. Reload.", "Задачу змінено. Перезавантажте.")}</div>
                      <Button className="btn" onPress={() => void load(projectId)}>
                        {tr("Reload", "Перезавантажити")}
                      </Button>
                    </div>
                  )}
                  {startError && <div role="alert">{tr("Olympus core error", "Помилка Olympus core")}</div>}
                </div>
              )}
              {task && !observer && (
                <IntakeDetail
                  key={`intake-${task.id}`}
                  client={client}
                  projectId={projectId}
                  task={task}
                  thread={linkedThread}
                  focus={focusTask === task.id}
                  onFocused={() => setFocusTask(null)}
                  replies={replies}
                  onReply={(thread, update) =>
                    setReplies((all) => ({ ...all, [thread]: update(all[thread] ?? "") }))
                  }
                  replyKeys={replyKeys.current}
                  onChanged={() => {
                    setAnalysis((count) => count + 1);
                    void refreshTasks(projectId);
                  }}
                />
              )}
              {task && runId && (
                <ProvenanceBanner client={client} projectId={projectId} runId={runId} changes={detail} />
              )}
              {task && runId && (
                <RunPanel
                  client={client}
                  projectId={projectId}
                  runId={runId}
                  task={task}
                  latestRunId={latestRunId}
                  detail={detail}
                  attempts={attempts}
                  artifacts={artifacts}
                  failures={failures}
                  lastOkAt={lastOkAt}
                  stale={stale}
                  banner={banner}
                  actions={actions}
                  observer={observer}
                />
              )}
            </div>
          </div>
        )}
        {!projectId && <p>{tr("No tasks in this project", "У проєкті немає задач")}</p>}
      </>
    );
  }
  return (
    <section aria-labelledby="poc-title" className="poc-run tasks-screen">
      <div className="kicker">
        <i /> OLYMPUS <span>/</span> {tr("TASKS", "ЗАДАЧІ")}
      </div>
      {title}
      {body}
    </section>
  );
}
