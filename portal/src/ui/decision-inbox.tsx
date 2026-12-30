import { Button } from "@heroui/react";
import { useEffect, useMemo, useState } from "react";
import { ApiError, createClient, getInboxItem, listInbox, resumeRun } from "../api/client.ts";
import { classify } from "../api/outcome.ts";
import { POLL_INTERVAL_MS, backoffMs } from "../api/poll.ts";
import type { InboxAction, InboxItem, InboxKind } from "../api/types.ts";
import { language, tr } from "./i18n.js";
import { reasonText, stepName } from "./names.ts";
import "../styles/decision-inbox.css";

const LOGIN = "/api/v1/auth/login?return_to=%2F%23inbox";

const KINDS: Record<InboxKind, () => string> = {
  human_decision: () => tr("Decision", "Рішення"),
  production_approval: () => tr("Production approval", "Погодження production"),
  rollback_approval: () => tr("Rollback approval", "Погодження відкату"),
  blocked_run: () => tr("Blocked run", "Заблокований запуск"),
  quota_parked: () => tr("Quota parked", "Очікує квоту"),
};

const ACTIONS: Record<InboxAction, () => string> = {
  decide: () => tr("Decide", "Вирішити"),
  open_portal_approval: () => tr("Approve in portal", "Погодити в порталі"),
  resume_run: () => tr("Resume run", "Відновити запуск"),
  resume_now: () => tr("Resume now", "Відновити зараз"),
  rerun_step: () => tr("Rerun step", "Повторити крок"),
  cancel_run: () => tr("Cancel run", "Скасувати запуск"),
};

type View =
  | { state: "loading" | "unauthenticated" | "denied" | "missing" | "error"; items?: undefined }
  | { state: "ready"; items: InboxItem[]; reconnecting?: boolean };

function refusal(err: unknown): View {
  if (err instanceof ApiError && err.code === "item_not_found") return { state: "missing" };
  const outcome = classify(err);
  return { state: outcome === "unauthenticated" || outcome === "denied" ? outcome : "error" };
}

/**
 * Reads one item, or the list of `kind`, and polls it. A transient failure keeps what was read and
 * retries with a backoff; signed out, denied and not found stop the poll. `reload` starts again.
 */
function useInbox(itemId: string | null, kind: InboxKind | "") {
  const client = useMemo(() => createClient(), []);
  const [view, setView] = useState<View>({ state: "loading" });
  const [epoch, setEpoch] = useState(0);
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let misses = 0;
    const poll = async () => {
      try {
        const items = itemId
          ? [await getInboxItem(client, itemId)]
          : (await listInbox(client, kind ? { kind } : {})).items;
        if (stopped) return;
        misses = 0;
        setView({ state: "ready", items });
      } catch (err) {
        if (stopped) return;
        const failed = refusal(err);
        if (failed.state !== "error") return setView(failed);
        misses += 1;
        setView((shown) => (shown.items ? { ...shown, reconnecting: true } : failed));
      }
      timer = setTimeout(poll, misses > 0 ? backoffMs(misses) : POLL_INTERVAL_MS);
    };
    // Rows of another filter must not stay on the screen.
    setView({ state: "loading" });
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [client, itemId, kind, epoch]);
  const resume = async (item: InboxItem) => {
    try {
      await resumeRun(client, item.project_id, item.run_id);
    } finally {
      // The list shows what the run is now.
      setEpoch((current) => current + 1);
    }
  };
  return { view, resume, reload: () => setEpoch((current) => current + 1) };
}

const when = (value: string | null) => (value ? new Date(value).toLocaleString(language()) : "—");
const reasonOf = (item: InboxItem) => (item.redacted ? tr("Hidden", "Приховано") : (item.reason ? (item.reason === item.node_key ? stepName(item.reason) : reasonText(item.reason)) : "—"));
const taskOf = (item: InboxItem) => [item.task_key, item.task_title].filter(Boolean).join(" ");
type Resume = (item: InboxItem) => Promise<void>;

const actionsOf = (item: InboxItem, onResume: Resume) => (
  <span className="inbox-actions">
    {item.actions.map((action) =>
      action === "resume_run" ? (
        <Button key={action} className="btn" onPress={() => void onResume(item).catch(() => {})}>
          {ACTIONS[action]()}
        </Button>
      ) : (
        <span key={action}>{ACTIONS[action]()}</span>
      ),
    )}
  </span>
);

/** The page that records an approval. A redacted item has no node key and gets no link. */
function ApprovalLink({ item }: { item: InboxItem }) {
  const approval = item.kind === "production_approval" || item.kind === "rollback_approval";
  if (!approval || item.redacted) return null;
  return (
    <a href={`#approval/${item.project_id}/${item.run_id}/${item.node_key}`}>
      {tr("Open approval page", "Відкрити сторінку погодження")}
    </a>
  );
}

type ProjectName = (item: InboxItem) => string;
type ViewProps = { item: InboxItem; onResume: Resume; projectName: ProjectName };

function ItemView({ item, onResume, projectName }: ViewProps) {
  const fields: [string, React.ReactNode][] = [
    [tr("Kind", "Тип"), KINDS[item.kind]()],
    [tr("Project", "Проєкт"), projectName(item)],
    [tr("Task", "Задача"), taskOf(item)],
    [
      tr("Run", "Запуск"),
      <a href={`#poc/${item.project_id}/run/${item.run_id}`}>{tr("Open run graph", "Відкрити граф запуску")}</a>,
    ],
    [tr("Step", "Крок"), item.node_key ? stepName(item.node_key) : "—"],
    [tr("Iteration", "Ітерація"), item.iteration == null ? "—" : item.iteration + 1],
    [tr("Reason", "Причина"), reasonOf(item)],
    [tr("Waiting since", "Очікує з"), when(item.since)],
    [tr("Deadline", "Термін"), when(item.deadline)],
    [tr("Actions", "Дії"), actionsOf(item, onResume)],
  ];
  return (
    <div className="inbox-panel">
      <h3>{tr("Inbox item", "Елемент вхідних")}</h3>
      <dl>
        {fields.map(([name, value]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      <ApprovalLink item={item} />
    </div>
  );
}

type TableProps = { items: InboxItem[]; onResume: Resume; projectName: ProjectName };

function ItemTable({ items, onResume, projectName }: TableProps) {
  if (items.length === 0) return <p>{tr("No pending decisions", "Немає рішень, що очікують")}</p>;
  const columns: [string, string | undefined][] = [
    [tr("Kind", "Тип"), "inbox-kind"],
    [tr("Project", "Проєкт"), "inbox-project"],
    [tr("Task", "Задача"), "inbox-task"],
    [tr("Reason", "Причина"), undefined],
    [tr("Waiting since", "Очікує з"), "inbox-time"],
    [tr("Deadline", "Термін"), "inbox-time"],
    [tr("Actions", "Дії"), "inbox-action-column"],
    [tr("Links", "Посилання"), "inbox-links"],
  ];
  return (
    <div className="inbox-scroll" role="region" aria-labelledby="inbox-title" tabIndex={0}>
      <table role="table" aria-label={tr("Decision inbox", "Вхідні рішення")}>
        <thead role="rowgroup">
          <tr role="row">
            {columns.map(([name, className]) => (
              <th role="columnheader" key={name} className={className}>
                {name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody role="rowgroup">
          {items.map((item) => {
            const cells: React.ReactNode[] = [
              KINDS[item.kind](),
              projectName(item),
              taskOf(item),
              reasonOf(item),
              when(item.since),
              when(item.deadline),
              actionsOf(item, onResume),
              <span className="inbox-actions">
                <a href={`#inbox/${item.id}`}>{tr("Open", "Відкрити")}</a>
                <ApprovalLink item={item} />
              </span>,
            ];
            return (
              <tr role="row" key={item.id} data-item-id={item.id}>
                {cells.map((cell, index) => (
                  <td
                    role="cell"
                    key={columns[index][0]}
                    data-label={columns[index][0]}
                    className={index === 2 ? "inbox-wide" : undefined}
                  >
                    {cell}
                  </td>
                ))}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

type Project = { id: string; name: string };

export function DecisionInbox({ itemId, projects = [] }: { itemId: string | null; projects?: Project[] }) {
  const projectName: ProjectName = (item) =>
    projects.find((project) => project.id === item.project_id)?.name ?? item.project_slug;
  const [kind, setKind] = useState<InboxKind | "">("");
  const { view, resume, reload } = useInbox(itemId, kind);

  let body;
  if (view.items) {
    body = itemId ? (
      <ItemView item={view.items[0]} onResume={resume} projectName={projectName} />
    ) : (
      <ItemTable items={view.items} onResume={resume} projectName={projectName} />
    );
  } else if (view.state === "loading") {
    body = (
      <div role="status" aria-busy="true">
        {tr("Loading inbox", "Завантаження вхідних")}
      </div>
    );
  } else if (view.state === "unauthenticated") {
    body = (
      <div className="inbox-panel">
        <p>{tr("Sign in to Olympus core", "Увійдіть в Olympus core")}</p>
        <a className="btn primary" href={LOGIN}>
          {tr("Sign in", "Sign in")}
        </a>
      </div>
    );
  } else if (view.state === "denied") {
    body = <div role="alert">{tr("Access denied", "Доступ заборонено")}</div>;
  } else if (view.state === "missing") {
    body = <div role="alert">{tr("Inbox item not found", "Елемент не знайдено")}</div>;
  } else {
    body = (
      <div className="inbox-row">
        <div role="alert">{tr("Olympus core error", "Помилка Olympus core")}</div>
        <Button className="btn" onPress={reload}>
          {tr("Retry", "Повторити")}
        </Button>
      </div>
    );
  }

  return (
    <section aria-labelledby="inbox-title" className="decision-inbox">
      <h2 id="inbox-title">{tr("Decision inbox", "Вхідні рішення")}</h2>
      <p className="hint">
        {tr(
          "Everything waiting for your decision: questions from a run, production and rollback approvals, blocked runs and runs parked on a quota.",
          "Усе, що чекає на ваше рішення: запитання із запусків, погодження production та відкату, заблоковані запуски й ті, що чекають квоту.",
        )}
      </p>
      {itemId ? (
        <a href="#inbox">{tr("Back to inbox", "Назад до вхідних")}</a>
      ) : (
        (view.state === "ready" || view.state === "loading") && (
          <label className="inbox-filter">
            <span>{tr("Kind filter", "Фільтр за типом")}</span>
            <select
              aria-label={tr("Kind filter", "Фільтр за типом")}
              value={kind}
              onChange={(e) => setKind(e.target.value as InboxKind | "")}
            >
              <option value="">{tr("All", "Усі")}</option>
              {Object.entries(KINDS).map(([value, name]) => (
                <option key={value} value={value}>
                  {name()}
                </option>
              ))}
            </select>
          </label>
        )
      )}
      {view.state === "ready" && view.reconnecting && (
        <div role="status">{tr("Reconnecting to Olympus core…", "Перепідключення до Olympus core…")}</div>
      )}
      {body}
    </section>
  );
}
