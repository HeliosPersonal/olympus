import { Button } from "@heroui/react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ApiError, createClient } from "../api/client.ts";
import { classify, runBanner } from "../api/outcome.ts";
import { POLL_INTERVAL_MS, backoffMs, isStale, shouldPoll } from "../api/poll.ts";
import {
  FIXTURE_SOURCE_REVISION,
  TASK_LIST_LIMIT,
  type ArtifactView,
  type AttemptView,
  type ProjectSummary,
  type RunDetail,
  type SessionState,
  type StartRunBody,
  type TaskReadView,
} from "../api/types.ts";
import { tr } from "./i18n.js";
import { RunAction, canRerun, useRunActions } from "./run-actions.tsx";
import { TaskIntake } from "./task-intake.tsx";
import "../styles/poc-run.css";

type Phase = "loading" | "unauthenticated" | "denied" | "error" | "ready";

const LOGIN = "/api/v1/auth/login?return_to=%2F%23poc";
const pad = (n: number) => String(n).padStart(2, "0");
const clock = (ms: number) => {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
};

function hashProject(): string | null {
  const [page, id] = location.hash.slice(1).split("/");
  return page === "poc" && id ? id : null;
}

export function PocRun() {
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
  const key = useRef<string | null>(null);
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
        const project = wanted ?? hashProject() ?? list[0]?.id ?? null;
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
        setTaskId((current) => (found.some((t) => t.id === current) ? current : (found[0]?.id ?? null)));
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
      if (wanted && wanted !== currentProject.current) void load(wanted);
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [load]);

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
    key.current ??= crypto.randomUUID();
    const body: StartRunBody = {
      task_id: task.id,
      expected_task_revision: task.revision,
      workflow_key: "default",
      source_revision: FIXTURE_SOURCE_REVISION,
      role_policy: { schema_version: 1, roles: {} },
      budget: { schema_version: 1, max_wall_clock_ms: 7200000, max_attempts_per_step: 3, max_cost_usd_micros: null },
      route: { schema_version: 1, kind: "production_only", targets: ["production"] },
    };
    try {
      const result = await client.startRun(projectId, body, key.current);
      key.current = null;
      if (!alive.current) return;
      const fresh = await client.listTasks(projectId);
      if (!alive.current) return;
      setTasks(fresh);
      setRunId(result.run.id);
    } catch (err) {
      if (!alive.current) return;
      if (err instanceof ApiError) key.current = null;
      const outcome = classify(err);
      if (outcome === "stale") setStaleRevision(true);
      else if (outcome === "unauthenticated" || outcome === "denied") fail(err);
      else setStartError(true);
    } finally {
      if (alive.current) setStarting(false);
    }
  }

  const title = (
    <h2 id="poc-title">{tr("Rust run", "Запуск у Rust")}</h2>
  );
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
      <div className="poc-panel">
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
        {projects.length > 1 && (
          <label className="poc-row">
            <span className="poc-muted">{tr("Rust project", "Проєкт Rust")}</span>
            <select
              value={projectId ?? ""}
              onChange={(e) => {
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
        {tasks.length === 0 && <p>{tr("No tasks in this project", "У проєкті немає задач")}</p>}
        {tasks.length > 1 && (
          <div className="poc-tasks">
            {tasks.map((t) => (
              <Button key={t.id} className="btn" aria-pressed={t.id === taskId} onPress={() => setTaskId(t.id)}>
                {t.task_key} {t.title}
              </Button>
            ))}
          </div>
        )}
        {tasks.length >= TASK_LIST_LIMIT && (
          <p className="poc-muted">
            {tr("Showing the first 100 tasks; there may be more.", "Показано перші 100 задач; їх може бути більше.")}
          </p>
        )}
        {tasks
          .filter((t) => t.id !== taskId && t.latest_run?.status === "blocked")
          .map((t) => (
            <div role="alert" key={t.id}>
              {tr("Run blocked", "Запуск заблоковано")}: {t.latest_run?.status_reason ?? "unknown"} ({t.task_key})
            </div>
          ))}
        {task && (
          <div className="poc-panel">
            <div className="poc-row">
              <h3>
                {task.task_key} {task.title}
              </h3>
              <span className="poc-muted">
                {tr("revision", "ревізія")} {task.revision}
              </span>
              <span className="poc-muted">
                {tr("latest run", "останній запуск")}: {latestStatus ?? tr("none", "немає")}
              </span>
            </div>
            <div className="poc-row">
              <Button
                className="btn primary"
                aria-disabled={observer ? "true" : undefined}
                onPress={() => void start()}
              >
                {tr("Start run", "Запустити")}
              </Button>
              {observer && (
                <span className="poc-muted">
                  {tr("Read-only access: observers cannot start runs", "Лише читання: спостерігачі не можуть запускати")}
                </span>
              )}
            </div>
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
        {task && runId && (
          <div className="poc-panel">
            {banner && (
              <div role="alert">
                {tr("Run blocked", "Запуск заблоковано")}: {banner.reason}
              </div>
            )}
            {failures > 0 && <div role="status">{tr("Reconnecting to Olympus core…", "Перепідключення до Olympus core…")}</div>}
            {actions.error && <div role="alert">{actions.error}</div>}
            {projectId && (status === "running" || status === "blocked") && (
              <div className="poc-row">
                <RunAction
                  label={tr("Cancel run", "Скасувати запуск")}
                  observer={observer}
                  onPress={() =>
                    void actions.act(() => client.cancelRun(projectId, runId, "Cancelled from the portal"))
                  }
                />
              </div>
            )}
            {stale && lastOkAt !== null && (
              <p className="poc-muted">
                {tr("Stale", "Застарілі")} · {tr("last update", "останнє оновлення")} {clock(lastOkAt)}
              </p>
            )}
            {detail && (
              <>
                <div className="poc-scroll">
                  <table>
                    <thead>
                      <tr>
                        <th>{tr("Node", "Вузол")}</th>
                        <th>{tr("Kind", "Тип")}</th>
                        <th>{tr("Iteration", "Ітерація")}</th>
                        <th>{tr("Status", "Статус")}</th>
                        <th>{tr("Reason", "Причина")}</th>
                        <th>{tr("Actions", "Дії")}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {detail.steps.map((s) => (
                        <tr key={s.id}>
                          <td>{s.node_key} </td>
                          <td>{s.node_kind} </td>
                          <td>{s.iteration} </td>
                          <td>{s.status} </td>
                          <td>{s.status_reason ?? "—"}</td>
                          <td>
                            {projectId &&
                              detail.run.id === latestRunId &&
                              task.state !== "cancelled" &&
                              canRerun(detail.run, s, detail.steps) && (
                              <RunAction
                                label={`${tr("Rerun", "Перезапустити")} ${s.node_key}`}
                                observer={observer}
                                onPress={() =>
                                  void actions.act(() => client.rerunFromStep(projectId, runId, s.node_key))
                                }
                              />
                            )}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <h3>{tr("Attempts", "Спроби")}</h3>
                <ul>
                  {attempts.map((a) => (
                    <li key={a.id}>
                      {a.node_key} #{a.attempt_no} {a.status}
                    </li>
                  ))}
                </ul>
                <h3>{tr("Artifacts", "Артефакти")}</h3>
                <ul>
                  {artifacts.map((a) => (
                    <li key={a.id}>
                      <a href={client.artifactUrl(a.project_id, a.id)} download>
                        {a.name}
                      </a>{" "}
                      {a.size_bytes} B · {a.sha256.slice(0, 12)}
                    </li>
                  ))}
                </ul>
              </>
            )}
          </div>
        )}
        {projectId && (
          <TaskIntake
            key={projectId}
            client={client}
            projectId={projectId}
            observer={observer}
            changes={[tasks, status]}
            onChanged={(selected) => void refreshTasks(projectId, selected)}
          />
        )}
      </>
    );
  }
  return (
    <section aria-labelledby="poc-title" className="poc-run">
      {title}
      {body}
    </section>
  );
}
