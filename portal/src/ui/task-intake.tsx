import { Button } from "@heroui/react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { ApiError, sourceRevision, cancelTask, submitFreeText, type OlympusClient } from "../api/client.ts";
import { formatAmount } from "../api/graph.ts";
import { TASK_LIST_LIMIT, type TaskBrief, type TaskReadView, type TaskState } from "../api/types.ts";
import { tr } from "./i18n.js";
import { SOURCE_LIMIT, scalarLength } from "./task-free-text.tsx";
import "../styles/task-intake.css";

const STATES: [TaskState, string, string][] = [
  ["draft", "Draft", "Чернетка"],
  ["backlog", "Backlog", "Беклог"],
  ["running", "Running", "Виконується"],
  ["blocked", "Blocked", "Заблоковано"],
  ["ready_for_release", "Ready for release", "Готово до релізу"],
  ["done", "Done", "Виконано"],
  ["cancelled", "Cancelled", "Скасовано"],
];
const LIVE = new Set(["running", "blocked", "cancelling"]);
const DEBOUNCE_MS = 300;

const stateLabel = (state: TaskState) => {
  const found = STATES.find(([value]) => value === state);
  return found ? tr(found[1], found[2]) : state;
};
const message = (err: unknown) =>
  err instanceof ApiError ? err.message : tr("Olympus core error", "Помилка Olympus core");

type RowProps = {
  task: TaskReadView;
  observer: boolean;
  busy: boolean;
  onQueue: (priority: number) => void;
  onStart: () => void;
  onCancel: () => void;
  onSaveBrief: (brief: TaskBrief, revision: number) => void;
};

/** The two fields a task needs before it can be queued. Notes stay as they are. */
function BriefForm({ task, observer, busy, onSave }: { task: TaskReadView; observer: boolean; busy: boolean; onSave: RowProps["onSaveBrief"] }) {
  const brief = (task.brief ?? {}) as Partial<TaskBrief>;
  const saved = {
    result: brief.expected_result ?? "",
    criteria: (brief.acceptance_criteria ?? []).join("\n"),
  };
  // Unsaved input and the revision it started from; it survives a newer revision of the task.
  const [draft, setDraft] = useState<(typeof saved & { revision: number }) | null>(null);
  const { result, criteria } = draft ?? saved;
  const criteriaLines = (text: string) => text.split("\n").map((line) => line.trim()).filter(Boolean);
  const stale = draft !== null && draft.revision !== task.revision;
  const landed =
    stale && draft.result.trim() === saved.result && criteriaLines(draft.criteria).join("\n") === saved.criteria;
  useEffect(() => {
    if (landed) setDraft(null);
  }, [landed]);
  const edit = (change: Partial<typeof saved>) =>
    setDraft((current) => ({ ...(current ?? { ...saved, revision: task.revision }), ...change }));
  return (
    <details>
      <summary>
        {tr("Brief", "Опис")} {task.task_key}
      </summary>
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
        <label>
          <span>{tr("Expected result", "Очікуваний результат")}</span>
          <input
            aria-label={`${tr("Expected result", "Очікуваний результат")} ${task.task_key}`}
            value={result}
            disabled={observer}
            onChange={(e) => edit({ result: e.target.value })}
          />
        </label>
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
        {stale && !landed && (
          <div className="poc-row">
            <span className="poc-muted">
              {tr("The task changed since you started editing.", "Задачу змінено після початку редагування.")}
            </span>
            <Button className="btn" onPress={() => setDraft(null)}>
              {tr("Discard my edits", "Відкинути мої зміни")}
            </Button>
          </div>
        )}
        <Button type="submit" className="btn" isDisabled={observer} aria-disabled={busy ? "true" : undefined}>
          {tr("Save brief", "Зберегти опис")} {task.task_key}
        </Button>
      </form>
    </details>
  );
}

function TaskRow({ task, observer, busy, onQueue, onStart, onCancel, onSaveBrief }: RowProps) {
  const [priority, setPriority] = useState(task.priority);
  useEffect(() => setPriority(task.priority), [task.priority]);
  // A disabled control drops the focus, so a call in flight only marks the controls.
  const pending = busy ? "true" : undefined;
  const queueable = task.queueable && (task.state === "draft" || task.state === "backlog");
  const cancellable = task.state !== "cancelled" && !LIVE.has(task.latest_run?.status ?? "");
  return (
    <li>
      <span className="poc-muted">{task.task_key}</span> <span>{task.title}</span>{" "}
      <span className="poc-tag">{stateLabel(task.state)}</span>{" "}
      <span className="poc-muted">
        {tr("priority", "пріоритет")} {task.priority}
      </span>
      {typeof task.cost_usd_micros === "number" && (
        <>
          {" "}
          <span className="poc-muted" title={tr("API-equivalent estimate", "Оцінка за цінами API")}>
            {`${tr("Cost", "Вартість")} ${formatAmount(task.cost_usd_micros, task.cost_usage, tr)}`}
          </span>
        </>
      )}
      <div className="poc-row poc-intake-actions">
        {queueable && (
          <>
            <select
              aria-label={`${tr("Priority", "Пріоритет")} ${task.task_key}`}
              value={priority}
              disabled={observer}
              aria-disabled={pending}
              onChange={(e) => setPriority(Number(e.target.value))}
            >
              {[1, 2, 3, 4, 5].map((value) => (
                <option key={value} value={value}>
                  {value}
                </option>
              ))}
            </select>
            <Button className="btn" isDisabled={observer} aria-disabled={pending} onPress={() => onQueue(priority)}>
              {tr("Queue", "У чергу")} {task.task_key}
            </Button>
          </>
        )}
        {task.state === "backlog" && (
          <Button className="btn primary" isDisabled={observer} aria-disabled={pending} onPress={onStart}>
            {tr("Start", "Почати")} {task.task_key}
          </Button>
        )}
        {cancellable && (
          <Button className="btn" isDisabled={observer} aria-disabled={pending} onPress={onCancel}>
            {tr("Cancel", "Скасувати")} {task.task_key}
          </Button>
        )}
      </div>
      {queueable && (
        <BriefForm task={task} observer={observer} busy={busy} onSave={onSaveBrief} />
      )}
    </li>
  );
}

type Props = {
  client: OlympusClient;
  projectId: string;
  observer: boolean;
  /** The list is read again when any of these changes. */
  changes: [unknown, unknown];
  /** Something was written; the screen reloads its tasks and selects the named one. */
  onChanged: (taskId?: string) => void;
  /** A free-text draft was created. */
  onSubmitted: (taskId: string) => void;
};

export function TaskIntake({ client, projectId, observer, changes, onChanged, onSubmitted }: Props) {
  const [tasks, setTasks] = useState<TaskReadView[]>([]);
  const [sentence, setSentence] = useState("");
  const [mode, setMode] = useState<"form" | "free">("form");
  const [description, setDescription] = useState("");
  const submission = useRef<{ text: string; key: string } | null>(null);
  const [state, setState] = useState<TaskState | "">("");
  const [search, setSearch] = useState("");
  const [q, setQ] = useState("");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [writeError, setWriteError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const inFlight = useRef(false);
  const [written, setWritten] = useState(0);
  // A write the list on the screen may not show yet.
  const unseen = useRef(false);
  const startKeys = useRef(new Map<string, { key: string; sourceRevision: string }>());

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

  async function write(call: () => Promise<string>) {
    if (observer || inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setWriteError(null);
    try {
      const saved = await call();
      unseen.current = true;
      setWritten((count) => count + 1);
      onChanged(saved);
    } catch (err) {
      setWriteError(message(err));
      // The refusal may come from a list that is out of date.
      onChanged();
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  function create(event: FormEvent) {
    event.preventDefault();
    if (!sentence.trim()) return;
    void write(async () => {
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
    void write(async () => {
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

  // A retry after a lost answer repeats the key, so it cannot start a second run.
  async function start(task: TaskReadView) {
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
  }

  return (
    <div className="poc-panel poc-intake">
      <h3>{tr("Quick intake", "Швидке додавання")}</h3>
      <p className="hint">
        {tr(
          "Form takes one sentence; Free text takes a longer description. Both create a draft. Nothing runs until you start the task. Priority 1 is the highest.",
          "Форма приймає одне речення, вільний текст — довший опис. Обидва створюють чернетку. Нічого не запускається, доки ви не почнете задачу. Пріоритет 1 — найвищий.",
        )}
      </p>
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
        <form className="poc-intake-fields" aria-label={tr("Quick intake", "Швидке додавання")} onSubmit={create}>
          <label className="poc-intake-fill">
            {tr("Task sentence", "Задача одним реченням")}
            <input
              placeholder={tr("Describe the task in one sentence", "Опишіть задачу одним реченням")}
              maxLength={200}
              value={sentence}
              disabled={observer}
              onChange={(e) => setSentence(e.target.value)}
            />
          </label>
          <Button type="submit" className="btn primary" isDisabled={observer} aria-disabled={busy ? "true" : undefined}>
            {tr("Create draft", "Створити чернетку")}
          </Button>
        </form>
      ) : (
        <form className="poc-compose" aria-label={tr("Quick intake", "Швидке додавання")} onSubmit={createFromText}>
          <label>
            <span>{tr("Task description", "Опис задачі")}</span>
            <textarea
              rows={5}
              placeholder={tr(
                "Describe what you need in your own words. The analyst will ask if something is unclear.",
                "Опишіть своїми словами, що потрібно. Аналітик запитає, якщо щось незрозуміло.",
              )}
              value={description}
              aria-invalid={invalid ? "true" : undefined}
              onChange={(e) => setDescription(e.target.value)}
            />
          </label>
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
              {length} / {SOURCE_LIMIT}
            </span>
          </div>
        </form>
      )}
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
      {writeError && <div role="alert">{writeError}</div>}
      {loadError && <div role="alert">{loadError}</div>}
      <ul className="poc-intake-list" aria-label={tr("Backlog", "Беклог")}>
        {tasks.map((task) => (
          <TaskRow
            key={task.id}
            task={task}
            observer={observer}
            busy={busy}
            onQueue={(priority) =>
              void write(async () => (await client.queueTask(projectId, task.id, { priority })).id)
            }
            onStart={() => void write(() => start(task))}
            onSaveBrief={(brief, revision) =>
              void write(async () => {
                const body = { expected_revision: revision, title: task.title, brief };
                return (await client.editTask(projectId, task.id, body)).id;
              })
            }
            onCancel={() =>
              void write(async () => {
                await cancelTask(client, projectId, task.id);
                return task.id;
              })
            }
          />
        ))}
      </ul>
      {tasks.length >= TASK_LIST_LIMIT && (
        <p className="poc-muted">
          {tr(
            "Showing the first 100 tasks; there may be more. Use the state filter or search to narrow the list.",
            "Показано перші 100 задач; їх може бути більше. Звузьте список фільтром стану або пошуком.",
          )}
        </p>
      )}
      {tasks.length === 0 && !loadError && <p className="poc-muted">{tr("No matching tasks", "Немає задач")}</p>}
    </div>
  );
}
