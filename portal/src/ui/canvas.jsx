import { runners, execution, displayRunner } from "../workflow/runners.js";
import React, { useRef, useState } from "react";
import {
  ReactFlow,
  Background,
  Controls,
  BaseEdge,
  getSmoothStepPath,
  Handle,
  Position,
  MarkerType,
  ReactFlowProvider,
  useReactFlow,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import {
  Code2,
  FlaskConical,
  GripVertical,
  Plus,
  ScanEye,
  ShieldCheck,
} from "lucide-react";
import { t, tr } from "./i18n.js";
import { roleLabel, stepName } from "./names.ts";
import { validate } from "../workflow/engine.js";
import { addBlock, blockProblem, paletteId } from "../data/core/workflow.js";
import "../styles/workflow-builder.css";
const palette = [
  ["dev", "Development", "Розробка", Code2],
  ["qa", "UI testing", "UI-тестування", FlaskConical],
  ["oracle", "Review", "Рев’ю", ScanEye],
];
function Block({ data }) {
  const I = palette.find((x) => x[0] === data.agent)?.[3] || ShieldCheck;
  return (
    <div className={"canvasblock " + (data.current ? "current" : "")}>
      <Handle type="target" position={Position.Left} />
      <I size={18} />
      <span>
        <b title={stepName(data.id, t(data.name))}>{stepName(data.id, t(data.name))}</b>
        <small title={data.runtime}>{data.runtime}</small>
        <small title={t(data.model)}>{t(data.model)}</small>
      </span>
      <GripVertical size={13} />
      <Handle type="source" position={Position.Right} />
    </div>
  );
}
const types = { block: Block };
// A rework edge goes back under the blocks, in its own lane, instead of through them.
function ReworkEdge({ data, style, markerEnd, ...ends }) {
  const [path] = getSmoothStepPath({ ...ends, centerY: data.lane, borderRadius: 10, offset: 16 });
  return <BaseEdge path={path} style={style} markerEnd={markerEnd} />;
}
const edgeTypes = { rework: ReworkEdge };
const ROLES = ["explorer", "analyst", "developer", "qa", "oracle"];
const kindName = (kind) =>
  ({
    agent: tr("Agent", "Агент"),
    join: tr("Join", "Обʼєднання"),
    gate: tr("Gate", "Гейт"),
    operation: tr("Operation", "Операція"),
    human: tr("Human approval", "Погодження людиною"),
    wait: tr("Wait", "Очікування"),
    llm: "LLM",
  })[kind] ?? kind;
/** What a block of the core runs with: agents on Claude Code, everything else as configured. */
function coreBinding(n, roles) {
  if (n.core.kind !== "agent") {
    return {
      runtime: kindName(n.core.kind),
      model: (n.core.config.operation || n.core.config.approval_scope || "").replace(/_/g, " "),
    };
  }
  const profile = roles?.find((r) => r.role === n.core.role)?.profile;
  return { runtime: "Claude Code", model: profile?.model || roleLabel(n.core.role) };
}
const checkCore = (draft) => {
  const problem = blockProblem(draft);
  if (problem) throw Error(problem);
};
// A merge needs the review of an Oracle, so the only one stays as it is.
const isLastOracle = (g, n) =>
  n.core.role === "oracle" && g.filter((x) => x.core.role === "oracle").length === 1;
// `core` edits a workflow of the Olympus core: it has no runtime or model per block.
function Canvas({ p, save, admin, busy, core = false, onChange }) {
  const canvas = useRef(null);
  const [g, G] = useState(structuredClone(p.graph)),
    [id, I] = useState(g[0].id),
    [edge, Edge] = useState(null),
    [kind, K] = useState("qa"),
    [note, S] = useState(""),
    [drag, Drag] = useState(null);
  const flow = useReactFlow(),
    n = g.find((x) => x.id === id) || g[0],
    edges = g.flatMap((n) =>
      n.deps.map((d) => ({ source: d, target: n.id, id: d + ">" + n.id })),
    ),
    at =
      edges.find((e) => e.id === edge) ||
      edges.find((e) => e.source === id) ||
      edges[0];
  const ranks = {};
  function rank(id) {
    return (ranks[id] ??=
      Math.max(-1, ...g.find((n) => n.id === id).deps.map(rank)) + 1);
  }
  const nodes = g.map((n) => {
    const peers = g.filter((m) => rank(m.id) === rank(n.id));
    return {
      id: n.id,
      type: "block",
      position:
        drag?.id === n.id
          ? drag.pos
          : n.pos || {
              x: rank(n.id) * 230,
              y: 100 + (peers.indexOf(n) - (peers.length - 1) / 2) * 110,
            },
      data: {
        ...n,
        ...(core
          ? coreBinding(n, p.roles)
          : {
              runtime: displayRunner(execution(p.profiles[n.agent], n)),
              model: n.model || p.profiles[n.agent].model,
            }),
        current: n.id === id,
      },
    };
  });
  // A rework edge sends the run back; it is drawn, not edited.
  const bottom = Math.max(...nodes.map((n) => n.position.y)) + 76;
  const reworks = core
    ? g.flatMap((n) =>
        n.core.rework
          .filter((e) => g.some((x) => x.id === e.to))
          .map((e) => ({
            id: "rework:" + n.id + ">" + e.to,
            source: n.id,
            target: e.to,
            selectable: false,
            focusable: false,
            type: "rework",
            style: { stroke: "#737189", strokeDasharray: "6 4" },
            markerEnd: { type: MarkerType.ArrowClosed, color: "#737189" },
          })),
      )
    : [];
  reworks.forEach((e, i) => (e.data = { lane: bottom + 22 + i * 11 }));
  /** Blocks the owner may not move or remove. */
  const fixed = core
    ? n.core.kind !== "agent" || isLastOracle(g, n) || g.some((x) => x.core.rework.some((e) => e.to === n.id))
    : n.environment || ["brief", "build", "test", "review", "stage", "prod"].includes(id);
  function update(next) {
    if (!admin) return false;
    try {
      (core ? checkCore : validate)(next);
      G(next);
      onChange?.();
      S(tr("Unpublished changes", "Неопубліковані зміни"));
      return true;
    } catch (e) {
      S(t(e.message));
      return false;
    }
  }
  function patch(values) {
    update(g.map((x) => (x.id === id ? { ...x, ...values } : x)));
  }
  function insert(k, atEdge = at) {
    if (!atEdge) return;
    const at = atEdge;
    const item = palette.find((x) => x[0] === k);
    if (!item) return;
    const newNode = core
        ? addBlock(g, k, item[1], [at.source])
        : { id: crypto.randomUUID().slice(0, 8), agent: k, name: item[1], deps: [at.source] },
      key = newNode.id;
    if (
      update([
        ...g.map((n) =>
          n.id === at.target
            ? { ...n, deps: n.deps.map((d) => (d === at.source ? key : d)) }
            : n,
        ),
        newNode,
      ])
    ) {
      I(key);
      Edge(key + ">" + at.target);
      requestAnimationFrame(() => fitCanvas(flow, key, 250));
    }
  }
  function fitCanvas(instance, key, duration = 0) {
    const narrow = canvas.current?.clientWidth < 920;
    const first = narrow && !duration && instance.getNode(key);
    // A narrow canvas opens with the block at the left, so that what follows it is in view.
    if (first) {
      const { x, y } = first.position;
      return instance.setViewport({ x: 24 - x, y: (canvas.current.clientHeight - 76) / 2 - y, zoom: 1 });
    }
    return instance.fitView(
      narrow
        ? { nodes: [{ id: key }], minZoom: 1, maxZoom: 1, duration }
        : core && !duration
          ? // A long workflow opens on its first blocks at a readable size; the rest is a pan away.
            { nodes: g.filter((x) => rank(x.id) < 6).map((x) => ({ id: x.id })), maxZoom: 1, duration }
          : { duration },
    );
  }
  return (
    <div className="workflow-builder">
      <div className="tools">
        <span className="mono">Workflow v{p.version}</span>
        <small role="status">{note}</small>
        {admin && (
          <button
            className="btn primary"
            aria-disabled={busy}
            onClick={async () => {
              if (await save(g)) S(t("Опубліковано для нових запусків"));
            }}
          >
            {t("Опублікувати")}
          </button>
        )}
      </div>
      <section>
        <div className="panelhead">
          <h2>{t("Конструктор потоку")}</h2>
          <small>
            {tr(
              "Pan to explore · select a connection to insert a block",
              "Переміщуй полотно · вибери зв’язок для вставки блоку",
            )}
          </small>
        </div>
        <div
          className="flowcanvas"
          ref={canvas}
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => {
            e.preventDefault();
            const kind = e.dataTransfer.getData("application/flux-block");
            const link = e.target.closest(".react-flow__edge");
            const edge = edges.find(
              (x) => x.id === link?.getAttribute("data-id"),
            );
            if (admin && kind && edge) insert(kind, edge);
            else if (kind)
              S(
                tr(
                  "Drop on a connection line to insert.",
                  "Перетягни на лінію зв’язку для вставки.",
                ),
              );
          }}
        >
          <ReactFlow
            nodes={nodes}
            edges={edges
              .map((e) => ({
                ...e,
                animated: e.id === at?.id,
                style: {
                  stroke: e.id === at?.id ? "#ba9cff" : "#737189",
                  strokeWidth: e.id === at?.id ? 3 : 2,
                },
                markerEnd: { type: MarkerType.ArrowClosed, color: "#ab99c4" },
              }))
              .concat(reworks)}
            nodeTypes={types}
            edgeTypes={edgeTypes}
            onInit={(instance) => void fitCanvas(instance, id)}
            minZoom={0.25}
            zoomOnScroll={false}
            nodesDraggable={admin}
            nodesConnectable={admin}
            deleteKeyCode={null}
            onNodeClick={(_, node) => {
              I(node.id);
              Edge(null);
            }}
            onEdgeClick={(_, e) => !e.id.startsWith("rework:") && Edge(e.id)}
            onNodesChange={(changes) => {
              for (const c of changes)
                if (c.type === "position" && c.position && admin) {
                  Drag({ id: c.id, pos: c.position });
                  if (c.dragging === false) {
                    G((prev) =>
                      prev.map((x) =>
                        x.id === c.id ? { ...x, pos: c.position } : x,
                      ),
                    );
                    S(
                      core
                        ? tr("Olympus core does not store the layout.", "Olympus core не зберігає розташування.")
                        : tr("Unpublished changes", "Неопубліковані зміни"),
                    );
                    Drag(null);
                  }
                }
            }}
            onConnect={(e) => {
              if (
                e.source !== e.target &&
                !g.find((n) => n.id === e.target).deps.includes(e.source)
              )
                update(
                  g.map((n) =>
                    n.id === e.target
                      ? { ...n, deps: [...n.deps, e.source] }
                      : n,
                  ),
                );
            }}
          >
            <Background color="#544b65" gap={18} />
            <Controls showInteractive={false} orientation="horizontal" />
          </ReactFlow>
        </div>
      </section>
      <div className="twocol workflow-editor">
        <section className="pad">
          <h2>{tr("Insert on a connection", "Вставити у зв’язок")}</h2>
          <label>
            {tr("Connection", "Зв’язок")}
            <select
              aria-label={tr("Connection", "Зв’язок")}
              value={at?.id || ""}
              onChange={(e) => Edge(e.target.value)}
            >
              {edges.map((e) => (
                <option key={e.id} value={e.id}>
                  {stepName(e.source, t(g.find((x) => x.id === e.source).name))} →{" "}
                  {stepName(e.target, t(g.find((x) => x.id === e.target).name))}
                </option>
              ))}
            </select>
          </label>
          <div className="modegrid">
            {palette.map(([k, en, uk, Icon]) => (
              <button
                key={k}
                draggable={admin}
                onDragStart={(e) =>
                  e.dataTransfer.setData("application/flux-block", k)
                }
                aria-pressed={kind === k}
                onClick={() => K(k)}
              >
                <Icon size={16} />
                {tr(en, uk)}
              </button>
            ))}
          </div>
          <button
            className="btn"
            disabled={!admin || !at}
            onClick={() => insert(kind)}
          >
            <Plus size={14} />
            {t("Додати блок")}
          </button>
        </section>
        <section className="pad">
          <h2>{tr("Block inspector", "Інспектор блоку")}</h2>
          <label>
            {t("Блок")}
            <select value={id} onChange={(e) => I(e.target.value)}>
              {g.map((x) => (
                <option key={x.id} value={x.id}>
                  {stepName(x.id, t(x.name))}
                </option>
              ))}
            </select>
          </label>
          <fieldset disabled={!admin} key={id}>
            <label>
              {t("Назва")}
              <input
                defaultValue={stepName(n.id, t(n.name))}
                onBlur={(e) => {
                  if (e.target.value !== stepName(n.id, t(n.name)))
                    patch({ name: e.target.value });
                }}
              />
            </label>
            {core ? (
              <CoreFields n={n} patch={patch} locked={isLastOracle(g, n)} />
            ) : (
              <>
            <div className="fields">
              <label>
                {t("Профіль агента")}
                <select
                  disabled={id === "prod" || Boolean(n.environment)}
                  value={n.agent}
                  onChange={(e) =>
                    patch({
                      agent: e.target.value,
                      model: "",
                      runner: "",
                      adapter: "",
                    })
                  }
                >
                  {Object.entries(p.profiles)
                    .filter(
                      ([k]) =>
                        !["assistant", "triage"].includes(k) &&
                        (id === "prod" || k !== "human"),
                    )
                    .map(([k, a]) => (
                      <option key={k} value={k}>
                        {t(a.name)}
                      </option>
                    ))}
                </select>
              </label>
              {!["human", "release"].includes(n.agent) && (
                <label>
                  {tr("Runtime override", "Виконавець блоку")}
                  <select
                    value={n.runner || ""}
                    onChange={(e) => {
                      const runner = e.target.value;
                      patch({
                        runner,
                        adapter:
                          runner === "custom"
                            ? p.profiles[n.agent].adapter || "custom-runner"
                            : runner,
                        model: runners[runner]?.models[0] || "",
                      });
                    }}
                  >
                    <option value="">
                      {tr("Inherit", "Успадкувати")} ·{" "}
                      {displayRunner(execution(p.profiles[n.agent]))}
                    </option>
                    {Object.entries(runners).map(([k, v]) => (
                      <option key={k} value={k}>
                        {v.name}
                      </option>
                    ))}
                  </select>
                </label>
              )}
            </div>
            {!["human", "release"].includes(n.agent) && (
              <div className="fields">
                <label>
                  {t("Модель цього блоку")}
                  <input
                    key={id + ":" + n.agent + ":" + n.runner + ":" + n.model}
                    defaultValue={n.model || ""}
                    placeholder={p.profiles[n.agent].model}
                    list="block-models"
                    onBlur={(e) => {
                      const model = e.target.value.trim();
                      if (model !== (n.model || ""))
                        patch({
                          model,
                          runner:
                            n.runner ||
                            (model
                              ? execution(p.profiles[n.agent]).runner
                              : ""),
                        });
                    }}
                  />
                  <datalist id="block-models">
                    {runners[
                      execution(p.profiles[n.agent], n).runner
                    ]?.models.map((m) => (
                      <option key={m} value={m} />
                    ))}
                  </datalist>
                </label>
                {n.runner === "custom" && (
                  <label>
                    {tr("Adapter ID", "Ідентифікатор адаптера")}
                    <input
                      key={id + n.runner}
                      defaultValue={n.adapter}
                      onBlur={(e) => {
                        if (
                          e.target.value.trim() &&
                          e.target.value !== n.adapter
                        )
                          patch({ adapter: e.target.value.trim() });
                        else e.target.value = n.adapter;
                      }}
                    />
                  </label>
                )}
              </div>
            )}

              </>
            )}

            {!fixed && (
              <label>
                {tr("Move block to connection", "Перемістити блок у зв’язок")}
                <select
                  value=""
                  onChange={(e) => {
                    const [source, target] = e.target.value.split(">");
                    const moved = g.map((x) => ({
                      ...x,
                      pos: undefined,
                      deps:
                        x.id === id
                          ? [source]
                          : [
                              ...new Set(
                                x.deps
                                  .flatMap((d) => (d === id ? n.deps : [d]))
                                  .map((d) =>
                                    x.id === target && d === source ? id : d,
                                  ),
                              ),
                            ],
                    }));
                    update(moved);
                  }}
                >
                  <option value="">
                    {tr("Choose connection…", "Обери зв’язок…")}
                  </option>
                  {edges
                    .filter((e) => e.source !== id && e.target !== id)
                    .map((e) => (
                      <option key={e.id} value={e.id}>
                        {stepName(e.source, t(g.find((x) => x.id === e.source).name))} →{" "}
                        {stepName(e.target, t(g.find((x) => x.id === e.target).name))}
                      </option>
                    ))}
                </select>
              </label>
            )}
            <h3>{t("Запуск після завершення блоків")}</h3>
            <div className="workflow-dependencies">
              {g
                .filter((x) => x.id !== id && x.id !== "prod")
                .map((x) => (
                  <label className="check" key={x.id}>
                    <input
                      type="checkbox"
                      checked={n.deps.includes(x.id)}
                      onChange={(e) =>
                        patch({
                          deps: e.target.checked
                            ? [...n.deps, x.id]
                            : n.deps.filter((k) => k !== x.id),
                        })
                      }
                    />
                    <span>{stepName(x.id, t(x.name))}</span>
                  </label>
                ))}
            </div>
            {!fixed && (
              <button
                className="btn"
                onClick={() => {
                  if (
                    update(
                      g
                        .filter((x) => x.id !== id)
                        .map((x) => ({
                          ...x,
                          deps: [
                            ...new Set(
                              x.deps.flatMap((d) => (d === id ? n.deps : [d])),
                            ),
                          ],
                        })),
                    )
                  )
                    I(core ? g.find((x) => x.id !== id).id : "brief");
                }}
              >
                {t("Видалити блок")}
              </button>
            )}
          </fieldset>
        </section>
      </div>
    </div>
  );
}
/** The role of an agent block; other blocks are what the core configured. */
function CoreFields({ n, patch, locked }) {
  if (n.core.kind !== "agent") {
    return (
      <p>
        {kindName(n.core.kind)} · <code>{n.id}</code>
      </p>
    );
  }
  return (
    <label>
      {tr("Role", "Роль")}
      <select
        disabled={locked}
        value={n.core.role || ""}
        onChange={(e) => patch({ agent: paletteId(e.target.value), core: { ...n.core, role: e.target.value } })}
      >
        {ROLES.map((role) => (
          <option key={role} value={role}>
            {roleLabel(role)}
          </option>
        ))}
      </select>
    </label>
  );
}
export function Builder(props) {
  return (
    <ReactFlowProvider>
      <Canvas {...props} />
    </ReactFlowProvider>
  );
}
