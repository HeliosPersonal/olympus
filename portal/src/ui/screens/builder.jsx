import React from "react";
import { Builder as Canvas } from "../canvas.jsx";

export function Builder({ actions, admin, busy, p }) {
  return (
    <Canvas
      key={p.id}
      admin={admin}
      p={p}
      busy={busy}
      save={(graph) => actions.publishWorkflow(p.id, graph)}
    />
  );
}
