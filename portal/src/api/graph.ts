// The run graph as data: layers, keyboard moves and the texts of a node. Pure, so Node loads it.
import type { GraphDef, GraphNodeDef, GraphNodeState, NodeStateName } from "./types.ts";

export type Translate = (en: string, uk: string) => string;

const english: Translate = (en) => en;

const STATE_LABELS: Record<NodeStateName, [string, string]> = {
  pending: ["Pending", "Очікує черги"],
  ready: ["Ready", "Готовий"],
  running: ["Running", "Виконується"],
  waiting: ["Waiting", "Чекає"],
  succeeded: ["Succeeded", "Успішно"],
  failed: ["Failed", "Збій"],
  rejected: ["Rejected", "Відхилено"],
  blocked: ["Blocked", "Заблоковано"],
  cancelled: ["Cancelled", "Скасовано"],
};

/** A layer per longest path over `next` edges; inside a layer, graph node order. */
export function layout(graph: GraphDef): {
  layers: string[][];
  positions: Record<string, { layer: number; row: number }>;
} {
  const depths = new Map<string, number>();
  const depth = (key: string): number => {
    const known = depths.get(key);
    if (known !== undefined) return known;
    const before = graph.edges.filter((e) => e.kind === "next" && e.to === key);
    const found = before.reduce((max, e) => Math.max(max, depth(e.from) + 1), 0);
    depths.set(key, found);
    return found;
  };
  const layers: string[][] = [];
  const positions: Record<string, { layer: number; row: number }> = {};
  for (const node of graph.nodes) {
    const layer = depth(node.key);
    while (layers.length <= layer) layers.push([]);
    positions[node.key] = { layer, row: layers[layer].length };
    layers[layer].push(node.key);
  }
  return { layers, positions };
}

export type Move = "next" | "prev" | "up" | "down" | "first" | "last";

export function neighbor(graph: GraphDef, key: string, move: Move): string | null {
  switch (move) {
    case "next":
      return graph.edges.find((e) => e.kind === "next" && e.from === key)?.to ?? null;
    case "prev":
      return graph.edges.find((e) => e.kind === "next" && e.to === key)?.from ?? null;
    case "first":
      return graph.nodes[0]?.key ?? null;
    case "last":
      return graph.nodes.at(-1)?.key ?? null;
    default: {
      const { layers, positions } = layout(graph);
      const at = positions[key];
      return at ? (layers[at.layer][at.row + (move === "down" ? 1 : -1)] ?? null) : null;
    }
  }
}

export function stateLabel(state: NodeStateName, t: Translate = english): string {
  return t(...STATE_LABELS[state]);
}

export function iterationLabel(node: GraphNodeState, t: Translate = english): string | null {
  if (!node.rework) return null;
  const current = node.iteration + 1;
  const label = `${t("iteration", "ітерація")} ${current}`;
  return node.iteration <= node.rework.max_iterations
    ? `${label} ${t("of", "з")} ${node.rework.max_iterations + 1}`
    : label;
}

export function accessibleName(node: GraphNodeState, def: GraphNodeDef, t: Translate = english): string {
  return [def.title, def.kind, stateLabel(node.state, t), iterationLabel(node, t)]
    .filter((part) => part !== null)
    .join(", ");
}

export function announcement(
  prev: GraphNodeState | undefined,
  next: GraphNodeState,
  title: string,
  t: Translate = english,
): string | null {
  if (!prev || prev.state === next.state) return null;
  return `${title} ${t("is now", "тепер:")} ${stateLabel(next.state, t)}`;
}

export function formatCost(usdMicros: number | null, t: Translate = english): string {
  if (usdMicros === null) return t("Usage not recorded yet", "Витрати ще не записані");
  return `$${(usdMicros / 1e6).toFixed(2)}`;
}
