// The read-only workflow graph of the Overview and Task screens.
import React from "react";
import { Box, Code2, FlaskConical, ListChecks, ScanEye, ShieldCheck, UploadCloud } from "lucide-react";
import { t as tx } from "./i18n.js";
import { labels } from "./common.jsx";
import { stepName } from "./names.ts";
const icons = {
  brief: ListChecks,
  build: Code2,
  test: FlaskConical,
  review: ScanEye,
  stage: UploadCloud,
  prod: ShieldCheck,
};
export function Graph({ graph, steps = {}, select, selectedId }) {
  const levels = {},
    level = (id) =>
      levels[id] ??
      (levels[id] =
        Math.max(-1, ...graph.find((n) => n.id === id).deps.map(level)) + 1);
  graph.forEach((n) => level(n.id));
  const cols = Math.max(...Object.values(levels)) + 1,
    rows = Math.max(
      ...graph.map(
        (n) => graph.filter((m) => level(m.id) === level(n.id)).length,
      ),
    );
  // A long workflow takes narrower columns, so that it fits the screen.
  const compact = cols > 7,
    w = Math.max(790, cols * (compact ? 126 : 180)),
    h = Math.max(192, rows * 88),
    pos = {};
  graph.forEach((n) => {
    const peers = graph.filter((m) => level(m.id) === level(n.id));
    pos[n.id] = [
      (w / cols) * (level(n.id) + 0.5),
      h / 2 + (peers.indexOf(n) - (peers.length - 1) / 2) * 84,
    ];
  });
  return (
    <div className="graphscroll">
      <div className={"graph" + (compact ? " compact" : "")} style={{ minWidth: w, height: h }}>
        <svg viewBox={"0 0 " + w + " " + h} preserveAspectRatio="none">
          {graph.flatMap((n) =>
            n.deps.map((d) => {
              const [x, y] = pos[d],
                [a, b] = pos[n.id],
                mid = (x + a) / 2,
                path =
                  "M " +
                  x +
                  " " +
                  y +
                  " C " +
                  mid +
                  " " +
                  y +
                  " " +
                  mid +
                  " " +
                  b +
                  " " +
                  a +
                  " " +
                  b;
              return (
                <g key={d + n.id}>
                  <path d={path} />
                  {["active", "done"].includes(steps[d]?.state) && (
                    <path className="flow" d={path} />
                  )}
                </g>
              );
            }),
          )}
        </svg>
        {graph.map((n) => {
          const I = icons[n.id] || Box,
            s = steps[n.id]?.state || "waiting",
            name = stepName(n.id, tx(n.name));
          return (
            <button
              key={n.id}
              style={{
                left: (pos[n.id][0] / w) * 100 + "%",
                top: pos[n.id][1],
              }}
              aria-pressed={selectedId ? n.id === selectedId : undefined}
              title={name + " · " + tx(labels[s])}
              className={"node " + s}
              onClick={() => select(n.id)}
            >
              <I size={17} aria-hidden="true" />
              <span>
                <b>{name}</b>
                <small>{tx(labels[s])}</small>
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
