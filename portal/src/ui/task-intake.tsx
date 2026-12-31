import { Button } from "@heroui/react";
import { ListChecks, ListTodo, Plus } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ApiError, sourceRevision, cancelTask, submitFreeText, type OlympusClient } from "../api/client.ts";
import { formatAmount } from "../api/graph.ts";
import { TASK_LIST_LIMIT, type TaskBrief, type TaskReadView, type TaskState } from "../api/types.ts";
import { tr } from "./i18n.js";
import { SOURCE_LIMIT, scalarLength } from "./task-free-text.tsx";
import "../styles/task-intake.css";

const STATES: [TaskState, string, string, string][] = [
  ["draft", "Draft", "Чернетка", ""],
  ["backlog", "Backlog", "Беклог", "active"],
  ["running", "Running", "Виконується", "running"],
  ["blocked", "Blocked", "Заблоковано", "blocked"],
  ["ready_for_release", "Ready for release", "Готово до релізу", "approval"],
  ["done", "Done", "Виконано", "done"],
  ["cancelled", "Cancelled", "Скасовано", ""],
];
/** A run in one of these states is live: the server refuses another run and the task cancel. */
export const LIVE_RUNS = new Set(["running", "blocked", "cancelling"]);
const DEBOUNCE_MS = 300;

const stateLabel = (state: TaskState) => {
  const found = STATES.find(([value]) => value === state);
  return found ? tr(found[1], found[2]) : state;
};
const message = (err: unknown) =>
  err instanceof ApiError ? err.message : tr("Olympus core error", "Помилка Olympus core");

export function StateBadge({ state }: { state: TaskState }) {
  const tone = STATES.find(([value]) => value === state)?.[3] ?? "";
  return (
    <span className={`tag ${tone}`}>
      <i />
      {stateLabel(state)}
    </span>
  );
}

export function CardHead({ icon, title, children }: { icon: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="tasks-card-head">
      <div className="headingicon">
        {icon}
        <h3>{title}</h3>
      </div>
      {children}
    </div>
  );
}

/** Whether the saved brief says enough for the server to queue the task. */
export function briefComplete(task: TaskReadView): boolean {
  const brief = (task.brief ?? {}) as Partial<TaskBrief>;
  return !!brief.expected_result?.trim() && (brief.acceptance_criteria?.length ?? 0) > 0;
}

/** Which card a refused write is reported in. */
type Source = "new" | "detail";

/** The writes of the screen, one at a time. */
export function useTaskWrites(observer: boolean, onChanged: (taskId?: string) => void) {
  const [error, setError] = useState<{ from: Source; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const inFlight = useRef(false);
  const [written, setWritten] = useState(0);
  // A write the list on the screen may not show yet.
  const unseen = useRef(false);

  async function write(from: Source, call: () => Promise<string>) {
    if (observer || inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setError(null);
    try {
      const saved = await call();
      unseen.current = true;
      setWritten((count) => count + 1);
      onChanged(saved);
    } catch (err) {
      setError({ from, text: message(err) });
      // The refusal may come from a list that is out of date.
      onChanged();
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  return {
    write,
    busy,
    written,
    unseen,
    clearError: () => setError(null),
    alert: (from: Source) => error?.from === from && <div role="alert">{error.text}</div>,
  };
}

export type TaskWrites = ReturnType<typeof useTaskWrites>;

/** Starts a queued task. A retry after a lost answer repeats the key, so it cannot start a second run. */
export function useTaskStart(client: OlympusClient) {
  const startKeys = useRef(new Map<string, { key: string; sourceRevision: string }>());
  return async (projectId: string, task: TaskReadView) => {
    const attempt = `${task.id}:${task.revision}`;
    try {
      let pending = startKeys.current.get(attempt);
      if (!pending) {
        pending = { key: crypto.randomUUID(), sourceRevision: await sourceRevision(client, projectId) };
        startKeys.current.set(attempt, pending);
      }
      const body = { expected_task_revision: task.revision, source_revision: pending.sourceRevision };
      await client.startTask(projectId, task.id, body, pending.key);
      startKeys.current.delete(attempt);
    } catch (err) {
      if (err instanceof ApiError) startKeys.current.delete(attempt);
      throw err;
    }
    return task.id;
  };
}

/** Unsent brief input and the revision it started from. */
export type BriefDraft = { result: string; criteria: string; revision: number };

type BriefProps = {
  task: TaskReadView;
  observer: boolean;
  busy: boolean;
  /** Kept by the parent, so it survives a look at another task. */
  draft: BriefDraft | null;
  onDraft: (draft: BriefDraft | null) => void;
  onSave: (brief: TaskBrief, revision: number) => void;
};

/** The two fields a task needs before it can be queued. Notes stay as they are. */
export function BriefForm({ task, observer, busy, draft, onDraft, onSave }: BriefProps) {
  const brief = (task.brief ?? {}) as Partial<TaskBrief>;
  const saved = {
    result: brief.expected_result ?? "",
    criteria: (brief.acceptance_criteria ?? []).join("\n"),
  };
  const { result, criteria } = draft ?? saved;
  const criteriaLines = (text: string) => text.split("\n").map((line) => line.trim()).filter(Boolean);
  // It survives a newer revision of the task.
  const stale = draft !== null && draft.revision !== task.revision;
  const landed =
    stale && draft.result.trim() === saved.result && criteriaLines(draft.criteria).join("\n") === saved.criteria;
  useEffect(() => {
    if (landed) onDraft(null);
  }, [landed]);
  const edit = (change: Partial<typeof saved>) =>
    onDraft({ ...(draft ?? { ...saved, revision: task.revision }), ...change });
  return (
    <div className="tasks-inset tasks-brief">
      <CardHead icon={<ListChecks />} title={tr("Brief", "Опис")} />
      <form
        className="poc-brief-form"
        aria-label={`${tr("Brief", "Опис")} ${task.task_key}`}
        onSubmit={(event) => {
          event.preventDefault();
          onSave(
            {
              schema_version: brief.schema_version ?? 1,
              expected_result: result.trim(),
              acceptance_criteria: criteriaLines(criteria),
              notes: brief.notes ?? "",
            },
            draft?.revision ?? task.revision,
          );
        }}
      >
        <div className="tasks-field">
          <label>
            <span>{tr("Expected result", "Очікуваний результат")}</span>
            <input
              aria-label={`${tr("Expected result", "Очікуваний результат")} ${task.task_key}`}
              value={result}
              disabled={observer}
              onChange={(e) => edit({ result: e.target.value })}
            />
          </label>
          <p className="hint">{tr("What should be true when the task is done.", "Що має бути правдою, коли задачу виконано.")}</p>
        </div>
        <div className="tasks-field">
          <label>
            <span>{tr("Acceptance criteria, one per line", "Критерії приймання, по одному в рядку")}</span>
            <textarea
              aria-label={`${tr("Acceptance criteria", "Критерії приймання")} ${task.task_key}`}
              rows={3}
              value={criteria}
              disabled={observer}
              onChange={(e) => edit({ criteria: e.target.value })}
            />
          </label>
          <p className="hint">{tr("Checks that show the result is right.", "Перевірки, які покажуть, що результат правильний.")}</p>
        </div>
        {stale && !landed && (
          <div className="poc-row">
            <span className="poc-muted">
              {tr("The task changed since you started editing.", "Задачу змінено після початку редагування.")}
            </span>
            <Button className="btn" onPress={() => onDraft(null)}>
              {tr("Discard my edits", "Відкинути мої зміни")}
            </Button>
          </div>
        )}
        <Button
          type="submit"
          className="btn"
          aria-label={`${tr("Save brief", "Зберегти опис")} ${task.task_key}`}
          isDisabled={observer}
          aria-disabled={busy ? "true" : undefined}
        >
          {tr("Save brief", "Зберегти опис")}
        </Button>
      </form>
    </div>
  );
}

type ActionProps = {
  client: OlympusClient;
  projectId: string;
  task: TaskReadView;
  observer: boolean;
  writes: TaskWrites;
  /** Status of the latest run, newer than the list's copy when it is polled. */
  runStatus: string | undefined;
  /** The start control, which the screen decides on. */
  children?: ReactNode;
};

/** Priority and queueing, the start control and the task cancel of one task. */
export function TaskActions({ client, projectId, task, observer, writes, runStatus, children }: ActionProps) {
  const [priority, setPriority] = useState(task.priority);
  useEffect(() => setPriority(task.priority), [task.priority]);
  // A disabled control drops the focus, so a call in flight only marks the controls.
  const pending = writes.busy ? "true" : undefined;
  const queueable = task.queueable && (task.state === "draft" || task.state === "backlog");
  const cancellable = task.state !== "cancelled" && !LIVE_RUNS.has(runStatus ?? "");
  return (
    <div className="tasks-actions">
      {queueable && (
        <>
          <label className="tasks-priority">
            <span>{tr("Priority", "Пріоритет")}</span>
            <select
              aria-label={`${tr("Priority", "Пріоритет")} ${task.task_key}`}
              value={priority}
              disabled={observer}
              aria-disabled={pending}
              onChange={(e) => setPriority(Number(e.target.value))}
            >
              {[1, 2, 3, 4, 5].map((value) => (
                <option key={value} value={value}>
                  {value} · {value < 3 ? tr("High", "Високий") : value > 3 ? tr("Low", "Низький") : tr("Normal", "Звичайний")}
                </option>
              ))}
            </select>
          </label>
          <Button
            className={task.state === "draft" && briefComplete(task) ? "btn primary" : "btn"}
            aria-label={`${tr("Queue", "У чергу")} ${task.task_key}`}
            isDisabled={observer || !briefComplete(task)}
            aria-disabled={pending}
            onPress={() =>
              void writes.write("detail", async () => (await client.queueTask(projectId, task.id, { priority })).id)
            }
          >
            {tr("Queue", "У чергу")}
          </Button>
        </>
      )}
      {children}
      {cancellable && (
        <Button
          className="btn tasks-cancel"
          aria-label={`${tr("Cancel", "Скасувати")} ${task.task_key}`}
          isDisabled={observer}
          aria-disabled={pending}
          onPress={() =>
            void writes.write("detail", async () => {
              await cancelTask(client, projectId, task.id);
              return task.id;
            })
          }
        >
          {tr("Cancel task", "Скасувати задачу")}
        </Button>
      )}
    </div>
  );
}

type NewProps = {
  client: OlympusClient;
  projectId: string;
  observer: boolean;
  writes: TaskWrites;
  /** A free-text draft was created. */
  onSubmitted: (taskId: string) => void;
};

export function NewTask({ client, projectId, observer, writes, onSubmitted }: NewProps) {
  const [sentence, setSentence] = useState("");
  const [mode, setMode] = useState<"form" | "free">("form");
  const [description, setDescription] = useState("");
  const submission = useRef<{ text: string; key: string } | null>(null);
  const { busy, write } = writes;

  function create(event: FormEvent) {
    event.preventDefault();
    if (!sentence.trim()) return;
    void write("new", async () => {
      const task = await client.createTask(projectId, sentence.trim());
      setSentence("");
      return task.id;
    });
  }

  const length = scalarLength(description);
  const invalid = length > SOURCE_LIMIT || description.includes("\u0000");

  function createFromText(event: FormEvent) {
    event.preventDefault();
    if (!length || invalid) return;
    void write("new", async () => {
      // A retry after a lost answer repeats the key, so it cannot create a second draft.
      let pending = submission.current;
      if (!pending || pending.text !== description) {
        pending = { text: description, key: crypto.randomUUID() };
        submission.current = pending;
      }
      const { task } = await submitFreeText(client, projectId, pending.text, pending.key);
      submission.current = null;
      setDescription("");
      onSubmitted(task.id);
      return task.id;
    });
  }

  const title = tr("New task", "Нова задача");
  return (
    <div className="poc-panel poc-intake tasks-new-card">
      <CardHead icon={<Plus />} title={title} />
      <div className="poc-intake-modes" role="radiogroup" aria-label={tr("Intake mode", "Спосіб додавання")}>
        {(
          [
            ["form", tr("Form", "Форма")],
            ["free", tr("Free text", "Вільний текст")],
          ] as const
        ).map(([value, label]) => (
          <label key={value}>
            <input
              type="radio"
              name="intake-mode"
              checked={mode === value}
              aria-disabled={observer && value === "free" ? "true" : undefined}
              onChange={() => {
                if (!(observer && value === "free")) setMode(value);
              }}
            />
            {label}
          </label>
        ))}
      </div>
      {mode === "form" ? (
        <form className="poc-compose" aria-label={title} onSubmit={create}>
          <label>
            <span>{tr("Task sentence", "Задача одним реченням")}</span>
            <input
              placeholder={tr("Describe the task in one sentence", "Опишіть задачу одним реченням")}
              maxLength={200}
              value={sentence}
              disabled={observer}
              onChange={(e) => setSentence(e.target.value)}
            />
          </label>
          <p className="hint">
            {tr(
              "The sentence becomes the title of a draft. You add the brief next.",
              "Речення стає назвою чернетки. Далі додаєте опис.",
            )}
          </p>
          <Button type="submit" className="btn primary" isDisabled={observer} aria-disabled={busy ? "true" : undefined}>
            {tr("Create draft", "Створити чернетку")}
          </Button>
        </form>
      ) : (
        <form className="poc-compose" aria-label={title} onSubmit={createFromText}>
          <label>
            <span>{tr("Task description", "Опис задачі")}</span>
            <textarea
              rows={5}
              placeholder={tr("Describe what you need in your own words.", "Опишіть своїми словами, що потрібно.")}
              value={description}
              aria-invalid={invalid ? "true" : undefined}
              onChange={(e) => setDescription(e.target.value)}
            />
          </label>
          <p className="hint">
            {tr(
              "An analyst turns it into a brief and may ask questions. If none answers, write the brief yourself.",
              "Аналітик перетворює текст на опис і може поставити запитання. Якщо ніхто не відповідає, напишіть опис самі.",
            )}
          </p>
          <div className="poc-row">
            <Button
              type="submit"
              className="btn primary"
              isDisabled={!length || invalid}
              aria-disabled={busy ? "true" : undefined}
            >
              {tr("Create draft", "Створити чернетку")}
            </Button>
            <span className="poc-muted">
              {length} / {SOURCE_LIMIT} {tr("characters", "символів")}
            </span>
          </div>
        </form>
      )}
      {writes.alert("new")}
    </div>
  );
}

type ListProps = {
  client: OlympusClient;
  projectId: string;
  writes: TaskWrites;
  /** The list is read again when any of these changes. */
  changes: [unknown, unknown];
  selected: string | null;
  onSelect: (taskId: string) => void;
  /** Alerts about the project's tasks, shown above the list. */
  children?: ReactNode;
};

export function TaskList({ client, projectId, writes, changes, selected, onSelect, children }: ListProps) {
  // null until the first answer.
  const [tasks, setTasks] = useState<TaskReadView[] | null>(null);
  const [state, setState] = useState<TaskState | "">("");
  const [search, setSearch] = useState("");
  const [q, setQ] = useState("");
  const [loadError, setLoadError] = useState<string | null>(null);
  const { written, unseen } = writes;

  useEffect(() => {
    const timer = setTimeout(() => setQ(search), DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [search]);

  useEffect(() => {
    let stale = false;
    client
      .listTasks(projectId, { order: "backlog", state: state || undefined, q: q || undefined })
      .then((found) => {
        if (stale) return;
        unseen.current = false;
        setTasks(found);
        setLoadError(null);
      })
      .catch((err) => {
        if (stale) return;
        setLoadError(
          unseen.current
            ? tr(
                "Saved, but the list could not be reloaded. Reload the page before repeating the action.",
                "Збережено, але список не вдалося оновити. Перезавантажте сторінку, перш ніж повторювати дію.",
              )
            : message(err),
        );
      });
    return () => {
      stale = true;
    };
  }, [client, projectId, state, q, written, ...changes]);

  const filtered = state !== "" || q !== "";
  return (
    <div className="poc-panel tasks-list-card">
      <CardHead icon={<ListTodo />} title={tr("Task list", "Список задач")} />
      <div className="poc-intake-fields">
        <label>
          {tr("State filter", "Фільтр стану")}
          <select
            aria-label={tr("State filter", "Фільтр стану")}
            value={state}
            onChange={(e) => setState(e.target.value as TaskState | "")}
          >
            <option value="">{tr("All", "Усі")}</option>
            {STATES.map(([value]) => (
              <option key={value} value={value}>
                {stateLabel(value)}
              </option>
            ))}
          </select>
        </label>
        <label className="poc-intake-fill">
          {tr("Search titles", "Пошук за назвою")}
          <input type="search" maxLength={100} value={search} onChange={(e) => setSearch(e.target.value)} />
        </label>
      </div>
      {children}
      {loadError && <div role="alert">{loadError}</div>}
      <ul className="poc-intake-list" aria-label={tr("Task list", "Список задач")}>
        {tasks?.map((task) => (
          <li key={task.id}>
            <button
              type="button"
              className="tasks-row"
              aria-pressed={task.id === selected}
              onClick={() => onSelect(task.id)}
            >
              <span className="mono">{task.task_key}</span> <span className="tasks-row-title">{task.title}</span>{" "}
              <span className="tasks-row-meta">
                <StateBadge state={task.state} />{" "}
                <span className="poc-muted">
                  {tr("Priority", "Пріоритет")} {task.priority}
                </span>
                {typeof task.cost_usd_micros === "number" && (
                  <>
                    {" "}
                    <span className="poc-muted" title={tr("API-equivalent estimate", "Оцінка за цінами API")}>
                      {`${tr("Cost", "Вартість")} ${formatAmount(task.cost_usd_micros, task.cost_usage, tr)}`}
                    </span>
                  </>
                )}
              </span>
            </button>
          </li>
        ))}
      </ul>
      {tasks && tasks.length >= TASK_LIST_LIMIT && (
        <p className="poc-muted">
          {tr(
            "Showing the first 100 tasks; there may be more. Use the state filter or search to narrow the list.",
            "Показано перші 100 задач; їх може бути більше. Звузьте список фільтром стану або пошуком.",
          )}
        </p>
      )}
      {tasks?.length === 0 && !loadError && (
        <p className="tasks-empty">
          {filtered
            ? tr("No matching tasks", "Немає задач за цим фільтром")
            : tr("No tasks in this project. Add one with New task.", "У проєкті немає задач. Додайте через «Нова задача».")}
        </p>
      )}
    </div>
  );
}
