import { stateLabel } from "../api/graph.ts";
import type { GraphNodeState, NodeStateName } from "../api/types.ts";
import { tr } from "./i18n.js";

type Props = { title: string; node: GraphNodeState };

/** The opened node: every iteration, its attempts, rework and join. */
export function RunNodeDetail({ title, node }: Props) {
  return (
    <aside className="poc-panel run-detail" aria-label={tr("Node detail", "Деталі вузла")}>
      <h3>{title}</h3>
      {node.iterations.map((i) => (
        <p key={i.step_id}>
          {tr("Iteration", "Ітерація")} {i.iteration + 1}:{" "}
          {stateLabel((i.status === "claimed" ? "running" : i.status) as NodeStateName, tr)}
        </p>
      ))}
      <p>{`${tr("Attempts", "Спроби")} ${node.attempt_count}`}</p>
      {node.rework && <p>{`${tr("Rework", "Доопрацювання")} ${node.rework.used}/${node.rework.max_iterations}`}</p>}
      {node.join && <p>{`${tr("Joined", "Об'єднано")} ${node.join.succeeded}/${node.join.required}`}</p>}
    </aside>
  );
}
