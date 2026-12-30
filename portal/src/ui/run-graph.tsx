import {
  Ban,
  CircleCheck,
  CircleDashed,
  CircleDot,
  CircleSlash,
  CircleX,
  Clock,
  OctagonAlert,
  Play,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { createClient } from "../api/client.ts";
import {
  accessibleName,
  announcement,
  describeUsage,
  formatAmount,
  formatCost,
  iterationLabel,
  layout,
  neighbor,
  stateLabel,
  type Move,
} from "../api/graph.ts";
import { classify } from "../api/outcome.ts";
import { POLL_INTERVAL_MS, backoffMs, isStale, shouldPoll } from "../api/poll.ts";
import type { Breakdown, GraphNodeState, NodeStateName, RunGraph } from "../api/types.ts";
import { tr } from "./i18n.js";
import { reasonText, statusWord, stepName } from "./names.ts";
import { RunNodeDetail } from "./run-node-detail.tsx";
import "../styles/poc-run.css";
import "../styles/run-graph.css";

const ICONS: Record<NodeStateName, LucideIcon> = {
  pending: CircleDashed,
  ready: CircleDot,
  running: Play,
  waiting: Clock,
  succeeded: CircleCheck,
  failed: CircleX,
  rejected: Ban,
  blocked: OctagonAlert,
  cancelled: CircleSlash,
};

const MOVES: Record<string, Move> = {
  ArrowRight: "next",
  ArrowLeft: "prev",
  ArrowUp: "up",
  ArrowDown: "down",
  Home: "first",
  End: "last",
};

// Node boxes and gaps in pixels; the lane above the first row carries the rework edges.
const WIDTH = 192;
const HEIGHT = 148;
const GAP_X = 48;
const GAP_Y = 20;
const LANE = 40;
const PAD = 8;

const pad = (n: number) => String(n).padStart(2, "0");
const clock = (ms: number) => {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
};

/** Polls the run graph with its ETag and keeps what the last change announced. */
function useRunGraph(projectId: string, runId: string) {
  const client = useMemo(() => createClient(), []);
  const [data, setData] = useState<RunGraph | null>(null);
  const [refused, setRefused] = useState<"unauthenticated" | "denied" | null>(null);
  const [failures, setFailures] = useState(0);
  const [lastOkAt, setLastOkAt] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [spoken, setSpoken] = useState("");

  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let misses = 0;
    let etag: string | undefined;
    let shown: RunGraph | null = null;
    const poll = async () => {
      try {
        const answer = await client.getRunGraph(projectId, runId, etag);
        if (stopped) return;
        misses = 0;
        setFailures(0);
        setLastOkAt(Date.now());
        if (answer.status === 200) {
          etag = answer.etag;
          const before = new Map(shown?.nodes.map((n) => [n.node_key, n]));
          const titles = new Map(answer.body.graph.nodes.map((n) => [n.key, n.title]));
          const changes = answer.body.nodes
            .map((n) => announcement(before.get(n.node_key), n, stepName(n.node_key, titles.get(n.node_key)), tr))
            .filter((text) => text !== null);
          if (changes.length > 0) setSpoken(changes.join(". "));
          shown = answer.body;
          setData(shown);
        }
        if (shown && !shouldPoll(shown.run.status)) return;
      } catch (err) {
        if (stopped) return;
        const outcome = classify(err);
        if (outcome === "unauthenticated" || outcome === "denied") return setRefused(outcome);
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
  }, [client, projectId, runId]);

  useEffect(() => {
    if (lastOkAt === null) return;
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [lastOkAt === null]);

  // A finished run is not polled, so its last answer does not age.
  const stale = data !== null && shouldPoll(data.run.status) && isStale(lastOkAt, now);
  return { data, refused, failures, staleSince: stale ? lastOkAt : null, spoken };
}

type TreeProps = { data: RunGraph; onOpen: (key: string) => void };

function Tree({ data, onOpen }: TreeProps) {
  const [focused, setFocused] = useState<string | null>(null);
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const { graph, nodes } = data;
  const { layers, positions } = layout(graph);
  const states = new Map(nodes.map((n) => [n.node_key, n]));
  const defs = new Map(graph.nodes.map((n) => [n.key, n]));
  const tabStop = focused ?? nodes.find((n) => n.is_active)?.node_key ?? graph.nodes[0]?.key;

  const left = (key: string) => PAD + positions[key].layer * (WIDTH + GAP_X);
  const top = (key: string) => LANE + positions[key].row * (HEIGHT + GAP_Y);
  const width = 2 * PAD + layers.length * (WIDTH + GAP_X) - GAP_X;
  const rows = Math.max(1, ...layers.map((l) => l.length));
  const height = LANE + rows * (HEIGHT + GAP_Y) - GAP_Y + PAD;

  function onKeyDown(event: KeyboardEvent, key: string) {
    const move = MOVES[event.key];
    if (!move || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    const target = neighbor(graph, key, move);
    if (target) buttons.current.get(target)?.focus();
  }

  function node(key: string, state: GraphNodeState) {
    const def = defs.get(key)!;
    const Icon = ICONS[state.state];
    const iteration = iterationLabel(state, tr);
    return (
      <button
        key={key}
        ref={(element) => {
          if (element) buttons.current.set(key, element);
          else buttons.current.delete(key);
        }}
        type="button"
        role="treeitem"
        data-node={key}
        className="run-node"
        style={{ left: left(key), top: top(key), width: WIDTH, height: HEIGHT }}
        aria-label={accessibleName(state, { ...def, title: stepName(def.key, def.title) }, tr)}
        title={stepName(def.key, def.title)}
        aria-current={state.is_active ? "step" : undefined}
        tabIndex={key === tabStop ? 0 : -1}
        onFocus={() => setFocused(key)}
        onKeyDown={(event) => onKeyDown(event, key)}
        onClick={() => onOpen(key)}
      >
        <strong className="run-node-title">{stepName(def.key, def.title)}</strong>
        <span className="run-node-state">
          <Icon aria-hidden="true" size={14} />
          {stateLabel(state.state, tr)}
        </span>
        {iteration && <span>{iteration}</span>}
        {state.join && <span>{`${state.join.succeeded} ${tr("of", "з")} ${state.join.required}`}</span>}
        {state.is_active && <span className="run-node-active">{tr("Active", "Активний")}</span>}
      </button>
    );
  }

  return (
    <div className="run-graph-scroll">
      <div
        role="tree"
        aria-label={tr("Workflow graph", "Граф workflow")}
        aria-describedby="graph-help"
        className="run-graph-canvas"
        style={{ width, height }}
      >
        <svg aria-hidden="true" width={width} height={height}>
          {graph.edges.map((edge) => {
            const { from, to, kind } = edge;
            if (kind === "next") {
              const x1 = left(from) + WIDTH;
              const y1 = top(from) + HEIGHT / 2;
              const x2 = left(to);
              const y2 = top(to) + HEIGHT / 2;
              const mid = (x1 + x2) / 2;
              return <path key={`${from}-${to}`} d={`M${x1} ${y1} C${mid} ${y1} ${mid} ${y2} ${x2} ${y2}`} />;
            }
            const x1 = left(from) + WIDTH / 2;
            const x2 = left(to) + WIDTH / 2;
            const lane = LANE - 20;
            return (
              <g key={`rework-${from}-${to}`}>
                <path className="run-edge-rework" d={`M${x1} ${top(from)} V${lane} H${x2} V${top(to)}`} />
                <text x={(x1 + x2) / 2} y={lane - 5} textAnchor="middle">
                  {`${tr("rework", "доопрацювання")} ≤ ${edge.max_iterations ?? 0}`}
                </text>
              </g>
            );
          })}
        </svg>
        {layers.flat().map((key) => {
          const state = states.get(key);
          return state ? node(key, state) : null;
        })}
      </div>
    </div>
  );
}

function UsageLines({ usage }: { usage: Breakdown | undefined }) {
  return describeUsage(usage, tr).map((line) => (
    <p key={line} className="poc-muted">
      {line}
    </p>
  ));
}

function Cost({ cost }: { cost: RunGraph["cost"] }) {
  const { run_usd_micros: run, task_usd_micros: task, pull_requests: pulls, run_usage, task_usage } = cost;
  if (run === null && task === null && !run_usage && !task_usage && pulls.length === 0) {
    return <p className="poc-muted">{formatCost(null, tr)}</p>;
  }
  return (
    <div className="poc-panel poc-panel-stack">
      <div>
        <h3>{`${tr("Run cost", "Вартість запуску")} ${formatAmount(run, run_usage, tr)}`}</h3>
        <UsageLines usage={run_usage} />
      </div>
      <div>
        <h3>{`${tr("Task cost", "Вартість задачі")} ${formatAmount(task, task_usage, tr)}`}</h3>
      </div>
      {pulls.length > 0 && (
        <div>
          <h3>{tr("Pull requests", "Pull request-и")}</h3>
          <ul aria-label={tr("Pull requests", "Pull request-и")}>
            {pulls.map((pull) => (
              <li key={pull.number}>
                <a href={pull.url} target="_blank" rel="noreferrer">
                  #{pull.number}
                </a>{" "}
                {formatAmount(pull.usd_micros, pull.usage, tr)}
                <UsageLines usage={pull.usage} />
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}

export function RunGraphPage({ projectId, runId }: { projectId: string; runId: string }) {
  const { data, refused, failures, staleSince, spoken } = useRunGraph(projectId, runId);
  const [opened, setOpened] = useState<string | null>(null);
  const section = useRef<HTMLElement>(null);
  const openedState = data?.nodes.find((n) => n.node_key === opened);

  function close(event: KeyboardEvent) {
    if (event.key !== "Escape" || !opened) return;
    setOpened(null);
    section.current?.querySelector<HTMLElement>(`[data-node="${CSS.escape(opened)}"]`)?.focus();
  }

  let body;
  if (refused === "unauthenticated") {
    const back = encodeURIComponent(`/${location.hash}`);
    body = (
      <div className="poc-panel">
        <p>{tr("Sign in to Olympus core", "Увійдіть в Olympus core")}</p>
        <a className="btn primary" href={`/api/v1/auth/login?return_to=${back}`}>
          {tr("Sign in", "Sign in")}
        </a>
      </div>
    );
  } else if (refused === "denied") {
    body = <div role="alert">{tr("Access denied", "Доступ заборонено")}</div>;
  } else {
    body = (
      <>
        {failures > 0 && <div role="status">{tr("Reconnecting to Olympus core…", "Перепідключення до Olympus core…")}</div>}
        {!data && (
          <div role="status" aria-busy="true">
            {tr("Loading from Olympus core", "Завантаження з Olympus core")}
            <div className="poc-skeleton" />
          </div>
        )}
        {staleSince !== null && (
          <p className="poc-muted">
            {tr("Stale", "Застарілі")} · {tr("last update", "останнє оновлення")} {clock(staleSince)}
          </p>
        )}
        {data && (
          <>
            <p className="poc-muted">
              {data.run.workflow_key} · {tr("revision", "ревізія")} {data.run.workflow_revision} ·{" "}
              {tr("run", "запуск")}: {statusWord(data.run.status)}
              {data.run.status_reason && ` (${reasonText(data.run.status_reason)})`}
            </p>
            <p className="poc-muted" id="graph-help">
              {tr(
                "Arrow keys move between nodes, Home and End jump, Enter opens a node, Escape closes it.",
                "Стрілки переходять між вузлами, Home і End — на край, Enter відкриває вузол, Escape закриває.",
              )}
            </p>
            <Tree data={data} onOpen={setOpened} />
            {openedState && (
              <RunNodeDetail
                title={stepName(openedState.node_key, data.graph.nodes.find((n) => n.key === opened)?.title)}
                node={openedState}
              />
            )}
          </>
        )}
        <div role="status" aria-live="polite" className="run-graph-live">
          {spoken}
        </div>
        {data && <Cost cost={data.cost} />}
      </>
    );
  }
  return (
    <section ref={section} className="poc-run run-graph" aria-label={tr("Run graph", "Граф запуску")} onKeyDown={close}>
      <a href={`#poc/${projectId}`}>{tr("Back to run", "Назад до запуску")}</a>
      <h2>{tr("Run graph", "Граф запуску")}</h2>
      {body}
    </section>
  );
}
