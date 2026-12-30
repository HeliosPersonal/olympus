import { Button } from "@heroui/react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  ApiError,
  getIntake,
  markMentionRead,
  replyToThread,
  resolveProposal,
  retryIntakeJob,
  unreadMentions,
  type OlympusClient,
} from "../api/client.ts";
import { backoffMs } from "../api/poll.ts";
import type {
  IntakeField,
  IntakeMention,
  IntakeStatus,
  IntakeView,
  TaskBrief,
  TaskReadView,
} from "../api/types.ts";
import { language, tr } from "./i18n.js";

export const SOURCE_LIMIT = 8000;
const REPLY_LIMIT = 4000;
const MAX_ATTEMPTS = 3;
const PROCESSING_POLL_MS = 1000;
const MENTION_POLL_MS = 5000;

/** Unicode scalar values after trimming, as the server counts them. */
export const scalarLength = (text: string) => [...text.trim()].length;

/** The task and thread a `#poc/{project}/task/{task}/thread/{thread}` address names. */
export type IntakeTarget = { project: string; task: string; thread: string | null };

/** The idempotency key of a reply whose answer is not known yet. */
export type PendingReply = { text: string; key: string };

export function hashTarget(): IntakeTarget | null {
  const [page, project, kind, task, sub, thread] = location.hash.slice(1).split("/");
  if (page !== "poc" || !project || kind !== "task" || !task) return null;
  return { project, task, thread: sub === "thread" && thread ? thread : null };
}

const threadHref = (project: string, task: string, thread: string) =>
  `#poc/${project}/task/${task}/thread/${thread}`;

const statusLabel = (status: IntakeStatus) =>
  ({
    processing: tr("Preparing brief", "Готуємо опис"),
    awaiting_reply: tr("Waiting for your reply", "Очікує на вашу відповідь"),
    brief_ready: tr("Brief ready", "Опис готовий"),
    review_required: tr("Review the proposed change", "Перегляньте запропоновану зміну"),
    manual_edit: tr("Complete the brief manually", "Доповніть опис вручну"),
    failed: tr("Analysis failed", "Аналіз не вдався"),
    closed: tr("Intake closed: the task is no longer a draft", "Прийом закрито: задача вже не чернетка"),
  })[status];

const failureLabel = (code: string | null) =>
  ({
    timeout: tr("The analyst did not answer in time.", "Аналітик не відповів вчасно."),
    invalid_output: tr("The analyst returned an unusable answer.", "Аналітик повернув непридатну відповідь."),
    provider_unavailable: tr("The analyst is unavailable.", "Аналітик недоступний."),
    lease_expired: tr("The analysis was interrupted.", "Аналіз перервано."),
  })[code ?? ""] ?? tr("The analysis did not finish.", "Аналіз не завершився.");

const fieldLabel = (field: string) =>
  ({
    title: tr("Title", "Назва"),
    notes: tr("Context", "Контекст"),
    expected_result: tr("Expected result", "Очікуваний результат"),
    acceptance_criteria: tr("Acceptance criteria", "Критерії приймання"),
  })[field] ?? field;

const lines = (value: unknown) =>
  (Array.isArray(value) ? value : [value]).filter((line): line is string => typeof line === "string" && line !== "");

function Diff({ fields }: { fields: IntakeField[] }) {
  return (
    <dl className="poc-diff">
      {fields.map(({ field, before, after }) => (
        <div key={field}>
          <dt>{fieldLabel(field)}</dt>
          <dd>
            {lines(before).map((line, index) => (
              <del key={`b${index}`}>{`− ${line}`}</del>
            ))}
            {lines(after).map((line, index) => (
              <ins key={`a${index}`}>{`+ ${line}`}</ins>
            ))}
          </dd>
        </div>
      ))}
    </dl>
  );
}

function CurrentBrief({ brief }: { brief: Partial<TaskBrief> }) {
  const criteria = brief.acceptance_criteria ?? [];
  if (!brief.expected_result && !brief.notes && criteria.length === 0) return null;
  return (
    <div className="poc-intake-block">
      <h4>{tr("Current brief", "Поточний опис")}</h4>
      {brief.expected_result && (
        <>
          <h5>{fieldLabel("expected_result")}</h5>
          <p className="poc-plain">{brief.expected_result}</p>
        </>
      )}
      {criteria.length > 0 && (
        <>
          <h5>{fieldLabel("acceptance_criteria")}</h5>
          <ul>
            {criteria.map((line, index) => (
              <li key={index}>{line}</li>
            ))}
          </ul>
        </>
      )}
      {brief.notes && (
        <>
          <h5>{fieldLabel("notes")}</h5>
          <p className="poc-plain">{brief.notes}</p>
        </>
      )}
    </div>
  );
}

type DetailProps = {
  client: OlympusClient;
  projectId: string;
  task: TaskReadView;
  /** The thread a link asked for. */
  thread: string | null;
  /** The owner asked to see this intake and it has not been shown yet. */
  focus: boolean;
  onFocused: () => void;
  /** Unsent replies and their keys by thread; the parent keeps them while other tasks are shown. */
  replies: Record<string, string>;
  onReply: (thread: string, update: (current: string) => string) => void;
  replyKeys: Map<string, PendingReply>;
  /** The analysis moved; the task and the mentions may have changed. */
  onChanged: () => void;
};

/** The free-text conversation of one task. A task without one shows nothing. */
export function IntakeDetail(props: DetailProps) {
  const { client, projectId, task, thread, focus, onFocused, replies, onReply, replyKeys, onChanged } = props;
  const [intake, setIntake] = useState<IntakeView | null>(null);
  const [loadFailure, setLoadFailure] = useState<"expired" | "unavailable" | null>(null);
  const [absent, setAbsent] = useState(false);
  const [reload, setReload] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const inFlight = useRef(false);
  const region = useRef<HTMLElement>(null);
  const notified = useRef<string | null>(null);
  const changed = useRef(onChanged);
  changed.current = onChanged;

  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let misses = 0;
    const read = async () => {
      let wait: number | null = null;
      try {
        const found = await getIntake(client, projectId, task.id);
        if (stopped) return;
        setIntake(found);
        setAbsent(false);
        setLoadFailure(null);
        misses = 0;
        if (found.status === "processing") wait = PROCESSING_POLL_MS;
        const signature = `${found.status}:${found.changes.length}`;
        if (notified.current !== signature) {
          notified.current = signature;
          changed.current();
        }
      } catch (err) {
        if (stopped) return;
        // A task created through the form has no intake, and only its submitter may read one.
        if (err instanceof ApiError && (err.status === 404 || err.status === 403)) {
          setIntake(null);
          setAbsent(true);
          setLoadFailure(null);
          return;
        }
        if (err instanceof ApiError && err.status === 401) {
          setLoadFailure("expired");
          return;
        }
        setLoadFailure("unavailable");
        misses += 1;
        wait = backoffMs(misses);
      }
      if (wait !== null) timer = setTimeout(read, wait);
    };
    void read();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [client, projectId, task.id, task.revision, task.state, reload]);

  const shown = intake !== null;
  useEffect(() => {
    if (!focus) return;
    if (!shown) {
      if (absent) onFocused();
      return;
    }
    const element = thread ? region.current?.querySelector<HTMLElement>(`[data-thread="${CSS.escape(thread)}"]`) : null;
    const target = element ?? region.current;
    target?.scrollIntoView({ block: "nearest" });
    target?.focus({ preventScroll: true });
    onFocused();
  }, [shown, absent, thread, focus]);

  async function act(call: () => Promise<unknown>, refusal: () => string) {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setError(null);
    try {
      await call();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) setError(refusal());
      else if (err instanceof ApiError) setError(err.message);
      else setError(tr("Olympus core did not answer. Try again.", "Olympus core не відповів. Спробуйте ще раз."));
    } finally {
      inFlight.current = false;
      setBusy(false);
      setReload((count) => count + 1);
    }
  }

  function send(event: FormEvent, threadId: string) {
    event.preventDefault();
    const reply = replies[threadId] ?? "";
    if (!reply.trim() || scalarLength(reply) > REPLY_LIMIT) return;
    void act(
      async () => {
        let pending = replyKeys.get(threadId);
        if (!pending || pending.text !== reply) {
          pending = { text: reply, key: crypto.randomUUID() };
          replyKeys.set(threadId, pending);
        }
        await replyToThread(client, projectId, task.id, threadId, pending.text, pending.key);
        replyKeys.delete(threadId);
        onReply(threadId, (current) => (current === reply ? "" : current));
      },
      () =>
        tr(
          "The thread is busy or no longer accepts replies. Your reply is kept; try again in a moment.",
          "Гілка зайнята або вже не приймає відповіді. Вашу відповідь збережено у полі; спробуйте трохи згодом.",
        ),
    );
  }

  const label = `${tr("Intake", "Прийом")} ${task.task_key}`;
  const failureAlert = loadFailure && (
    <div role="alert">
      {loadFailure === "expired"
        ? tr(
            "Your session expired. Sign in again to see the conversation.",
            "Сесія завершилась. Увійдіть знову, щоб побачити обговорення.",
          )
        : tr(
            "The intake conversation could not be loaded. Trying again.",
            "Не вдалося завантажити обговорення. Пробуємо ще раз.",
          )}
    </div>
  );
  if (!intake) return failureAlert || null;
  const { active_job: job, proposal } = intake;
  const decide = (action: "apply" | "dismiss") =>
    void act(
      async () => {
        if (proposal) {
          await resolveProposal(client, projectId, task.id, proposal.id, action, proposal.expected_revision);
        }
      },
      () =>
        tr(
          "The task changed in the meantime. Review the proposal again.",
          "Тим часом задачу змінено. Перегляньте пропозицію ще раз.",
        ),
    );
  const sourceMessage = (id: string) => {
    const element = region.current?.querySelector<HTMLElement>(`[data-message="${CSS.escape(id)}"]`);
    element?.scrollIntoView({ block: "nearest" });
    element?.focus({ preventScroll: true });
  };
  return (
    <section ref={region} className="poc-panel poc-panel-stack poc-free-text" aria-label={label} tabIndex={-1}>
      <div className="poc-row">
        <h3>{label}</h3>
        <span className="poc-tag" aria-live="polite">
          {statusLabel(intake.status)}
        </span>
      </div>
      {failureAlert}
      {intake.status === "processing" && (
        <>
          <div className="poc-skeleton" />
          <p className="hint">
            {tr(
              "No analyst may be running, so this can stay as it is. You do not have to wait: write the brief by hand below. Queueing the task closes the analysis.",
              "Аналітик може бути не запущений, тоді статус не зміниться. Чекати не потрібно: заповніть опис нижче вручну. Постановка в чергу закриває аналіз.",
            )}
          </p>
        </>
      )}
      {intake.status === "failed" && job && (
        <div className="poc-row">
          <span>{failureLabel(job.failure_code)}</span>
          {job.attempt < MAX_ATTEMPTS ? (
            <Button
              className="btn"
              aria-disabled={busy ? "true" : undefined}
              onPress={() =>
                void act(
                  () => retryIntakeJob(client, projectId, task.id, job.id, job.attempt),
                  () => tr("This analysis can no longer be retried.", "Цей аналіз уже не можна повторити."),
                )
              }
            >
              {tr("Retry", "Повторити")}
            </Button>
          ) : (
            <span className="poc-muted">
              {tr("No attempts left. Edit the brief manually.", "Спроби вичерпано. Відредагуйте опис вручну.")}
            </span>
          )}
        </div>
      )}
      <div className="poc-intake-block">
        <h4>{tr("Your description", "Ваш опис")}</h4>
        <p className="poc-plain">{intake.source_text}</p>
      </div>
      {proposal && (
        <section className="poc-intake-block poc-proposal" aria-label={tr("Proposed change", "Запропонована зміна")}>
          <h4>{tr("Proposed change", "Запропонована зміна")}</h4>
          <p className="poc-muted">
            {tr(
              "You edited the draft while the analyst was working. Choose which version to keep.",
              "Ви редагували чернетку під час роботи аналітика. Оберіть, яку версію залишити.",
            )}
          </p>
          <Diff fields={proposal.fields} />
          <div className="poc-row">
            <Button className="btn primary" aria-disabled={busy ? "true" : undefined} onPress={() => decide("apply")}>
              {tr("Apply", "Застосувати")}
            </Button>
            <Button className="btn" aria-disabled={busy ? "true" : undefined} onPress={() => decide("dismiss")}>
              {tr("Dismiss", "Відхилити")}
            </Button>
          </div>
        </section>
      )}
      <CurrentBrief brief={(task.brief ?? {}) as Partial<TaskBrief>} />
      {intake.threads.map((item) => (
        <div className="poc-intake-block poc-thread" key={item.id} data-thread={item.id} tabIndex={-1}>
          <h4>
            <a href={threadHref(projectId, task.id, item.id)}>{tr("Thread", "Гілка")}</a>{" "}
            <span className="poc-muted">
              {item.state === "open" ? tr("open", "відкрита") : tr("resolved", "вирішена")}
            </span>
          </h4>
          <ol>
            {item.messages.map((entry) => (
              <li key={entry.id} data-message={entry.id} data-author={entry.author_kind} tabIndex={-1}>
                <span className="poc-muted">
                  {entry.author_kind === "analyst" ? tr("Analyst", "Аналітик") : tr("You", "Ви")}
                  {" · "}
                  {new Date(entry.created_at).toLocaleTimeString(language(), { hour: "2-digit", minute: "2-digit" })}
                </span>
                <p className="poc-plain">{entry.text}</p>
              </li>
            ))}
          </ol>
          {item.state === "open" && intake.status !== "closed" && (
            <form className="poc-compose" onSubmit={(event) => send(event, item.id)}>
              <label>
                <span>{tr("Reply to the analyst", "Відповідь аналітику")}</span>
                <textarea
                  rows={2}
                  value={replies[item.id] ?? ""}
                  aria-invalid={scalarLength(replies[item.id] ?? "") > REPLY_LIMIT ? "true" : undefined}
                  onChange={(e) => {
                    const text = e.target.value;
                    onReply(item.id, () => text);
                  }}
                />
              </label>
              <Button
                type="submit"
                className="btn primary"
                isDisabled={!replies[item.id]?.trim() || scalarLength(replies[item.id] ?? "") > REPLY_LIMIT}
                aria-disabled={busy ? "true" : undefined}
              >
                {tr("Reply", "Відповісти")}
              </Button>
            </form>
          )}
        </div>
      ))}
      {error && <div role="alert">{error}</div>}
      {intake.changes.length > 0 && (
        <div className="poc-intake-block">
          <h4>{tr("Changes by the analyst", "Зміни від аналітика")}</h4>
          {[...intake.changes].reverse().map((change) => (
            <div key={change.job_id}>
              <div className="poc-row">
                <h5>
                  {tr("Revision", "Ревізія")} {change.revision}
                </h5>
                {change.reply_id ? (
                  <Button className="btn" onPress={() => sourceMessage(change.reply_id as string)}>
                    {tr("Show the reply behind it", "Показати відповідь-джерело")}
                  </Button>
                ) : (
                  <span className="poc-muted">{tr("from your description", "з вашого опису")}</span>
                )}
              </div>
              <Diff fields={change.fields} />
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

type MentionsProps = {
  client: OlympusClient;
  projectId: string;
  tasks: TaskReadView[];
  /** The thread the owner is looking at; its mentions count as read. */
  openThread: string | null;
  /** The mentions are read again when this changes. */
  changes: number;
  onOpen: (target: IntakeTarget) => void;
};

/** Unread analyst questions of the signed-in owner, each a link to its thread. */
export function IntakeMentions({ client, projectId, tasks, openThread, changes, onOpen }: MentionsProps) {
  const [mentions, setMentions] = useState<IntakeMention[]>([]);
  const [round, setRound] = useState(0);

  useEffect(() => {
    const timer = setInterval(() => {
      if (document.visibilityState === "visible") setRound((count) => count + 1);
    }, MENTION_POLL_MS);
    return () => clearInterval(timer);
  }, []);

  useEffect(() => {
    let stale = false;
    unreadMentions(client, projectId)
      .then((found) => {
        if (!stale) setMentions(found.items);
      })
      // The notification is a shortcut; the conversation on the task stays reachable.
      .catch(() => {});
    return () => {
      stale = true;
    };
  }, [client, projectId, changes, round]);

  function read(thread: string) {
    for (const mention of mentions.filter((entry) => entry.thread_id === thread)) {
      void markMentionRead(client, projectId, mention.id).catch(() => {});
    }
    setMentions((current) => current.filter((entry) => entry.thread_id !== thread));
  }

  useEffect(() => {
    if (openThread && mentions.some((entry) => entry.thread_id === openThread)) read(openThread);
  }, [openThread, mentions]);

  const unread = mentions.filter(
    (entry, index) => mentions.findIndex((other) => other.thread_id === entry.thread_id) === index,
  );
  if (unread.length === 0) return null;
  return (
    <nav className="poc-panel poc-mentions" aria-label={tr("Questions from the analyst", "Запитання від аналітика")}>
      {unread.map((mention) => (
        <a
          key={mention.id}
          className="btn"
          href={threadHref(projectId, mention.task_id, mention.thread_id)}
          onClick={() => {
            read(mention.thread_id);
            // The address changes only after this handler, so the target comes from the mention.
            onOpen({ project: projectId, task: mention.task_id, thread: mention.thread_id });
          }}
        >
          {tr("Open question for", "Відкрите запитання щодо")}{" "}
          {tasks.find((entry) => entry.id === mention.task_id)?.task_key ?? tr("a task", "задачі")}
        </a>
      ))}
    </nav>
  );
}
