import React, { useEffect, useState } from "react";
import { Builder as Canvas } from "../canvas.jsx";
import { tr } from "../i18n.js";

export function Builder({ actions, admin, busy, p, source }) {
  if (source.kind === "core") return <CoreBuilder actions={actions} admin={admin} p={p} />;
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

/** The canvas edits one revision; a newer one is taken only when there is nothing to lose. */
function CoreBuilder({ actions, admin, p }) {
  const [shown, setShown] = useState(null);
  const [dirty, setDirty] = useState(false);
  const [busy, setBusy] = useState(false);
  const newer = shown && p.graph.length > 0 && p.version > shown.revision;
  const open = () => {
    setShown({ graph: p.graph, revision: p.version, mount: (shown?.mount ?? 0) + 1 });
    setDirty(false);
  };
  useEffect(() => {
    if (p.graph.length > 0 && (!shown || (newer && !dirty))) open();
  }, [p.graph, p.version]);

  if (!shown) {
    return (
      <section className="pad" role="status">
        {p.workflowMissing
          ? tr("This project has no published workflow.", "У цього проєкту немає опублікованого workflow.")
          : tr("Loading the published workflow…", "Завантажуємо опублікований workflow…")}
      </section>
    );
  }
  return (
    <>
      {newer && dirty && !busy && (
        <div role="status" className="error">
          {tr("A newer revision was published.", "Опубліковано новішу ревізію.")}{" "}
          <button className="btn" onClick={open}>
            {tr("Discard my changes and open it", "Відкинути мої зміни й відкрити її")}
          </button>
        </div>
      )}
      <Canvas
        key={shown.mount}
        core
        admin={admin}
        p={{ ...p, graph: shown.graph, version: shown.revision }}
        busy={busy}
        onChange={() => setDirty(true)}
        save={async (graph) => {
          setBusy(true);
          try {
            const revision = await actions.publishWorkflow(p.id, graph, shown.revision);
            if (!revision) return false;
            setShown((current) => ({ ...current, revision }));
            setDirty(false);
            return true;
          } finally {
            setBusy(false);
          }
        }}
      />
    </>
  );
}
