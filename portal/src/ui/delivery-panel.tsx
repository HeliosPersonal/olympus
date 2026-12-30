// The role branches of a run and the commit pairs verified for it.
import { useEffect, useState } from "react";
import { getDelivery, type OlympusClient } from "../api/client.ts";
import { POLL_INTERVAL_MS, backoffMs, shouldPoll } from "../api/poll.ts";
import type { DeliveryEvidence } from "../api/types.ts";
import { tr } from "./i18n.js";

type Props = {
  client: OlympusClient;
  projectId: string;
  runId: string;
  /** Status of the run, `null` until it is read. */
  status: string | null;
};

const short = (sha: string) => sha.slice(0, 7);

export function DeliveryPanel({ client, projectId, runId, status }: Props) {
  const [evidence, setEvidence] = useState<DeliveryEvidence | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let misses = 0;
    const poll = async () => {
      try {
        const read = await getDelivery(client, projectId, runId);
        if (stopped) return;
        misses = 0;
        setEvidence(read);
        setFailed(false);
        // A new status of the run starts this effect again, so the last state is read too.
        if (status !== null && !shouldPoll(status)) return;
      } catch {
        if (stopped) return;
        misses += 1;
        setFailed(true);
      }
      timer = setTimeout(poll, misses > 0 ? backoffMs(misses) : POLL_INTERVAL_MS);
    };
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [client, projectId, runId, status]);

  let body = null;
  if (failed) {
    body = <p>{tr("Delivery evidence unavailable", "Докази доставки недоступні")}</p>;
  } else if (evidence && evidence.branches.length === 0 && evidence.verdicts.length === 0) {
    body = <p>{tr("No delivery evidence yet", "Доказів доставки ще немає")}</p>;
  } else if (evidence) {
    body = (
      <ul>
        {evidence.branches.map((b) => (
          <li key={b.role}>
            {`${tr("Branch", "Гілка")} ${b.role} ${b.branch} ${
              b.head_sha ? short(b.head_sha) : tr("no commits yet", "ще без комітів")
            }`}
          </li>
        ))}
        {evidence.verdicts.map((v) => (
          <li key={v.id}>
            {`${tr("Verified pair developer", "Перевірена пара developer")} ${short(v.developer_sha)} qa ${short(
              v.qa_sha,
            )} ${tr("brief revision", "ревізія брифу")} ${v.brief_revision} ${v.outcome} ${v.status}`}
          </li>
        ))}
      </ul>
    );
  }

  return (
    <section className="delivery-evidence" aria-labelledby="delivery-title">
      <h3 id="delivery-title">{tr("Delivery evidence", "Докази доставки")}</h3>
      {body}
    </section>
  );
}
