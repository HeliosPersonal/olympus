import React from "react";
import { Metrics as Report, CoreMetrics } from "../metrics.jsx";
import { Stats } from "../common.jsx";

export function Metrics({ source, actions, data, p, tasks }) {
  const cards = (stats) => <Stats data={stats} />;
  if (source.kind !== "core") return <Report tasks={tasks} cards={cards} />;
  return (
    <CoreMetrics
      key={p.id}
      usage={data.usage?.projectId === p.id ? data.usage : null}
      tasks={tasks}
      setPeriod={actions.setUsagePeriod}
      cards={cards}
    />
  );
}
