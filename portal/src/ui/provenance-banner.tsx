import { useEffect, useState } from "react";
import { getProvenance, type OlympusClient } from "../api/client.ts";
import { provenanceText, type ProvenanceEvent } from "../api/provenance.ts";
import { tr } from "./i18n.js";

/** Says that a run was steered from Telegram. `changes` is any value that moves when the run does. */
export function ProvenanceBanner({
  client,
  projectId,
  runId,
  changes,
}: {
  client: OlympusClient;
  projectId: string;
  runId: string;
  changes: unknown;
}) {
  const [found, setFound] = useState<{ runId: string; events: ProvenanceEvent[] } | null>(null);
  useEffect(() => {
    let stopped = false;
    getProvenance(client, projectId, runId).then(
      ({ events }) => {
        if (!stopped) setFound({ runId, events });
      },
      () => {
        if (!stopped) setFound(null);
      },
    );
    return () => {
      stopped = true;
    };
  }, [client, projectId, runId, changes]);

  const text = found?.runId === runId ? provenanceText(found.events, tr) : null;
  return text === null ? null : (
    <div role="status" data-testid="provenance-banner">
      {text}
    </div>
  );
}
