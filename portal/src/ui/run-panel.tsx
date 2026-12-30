// The run of the selected task: banner, actions, delivery evidence, step table, attempts and artifacts.
import type { OlympusClient } from "../api/client.ts";
import type { runBanner } from "../api/outcome.ts";
import type { ArtifactView, AttemptView, RunDetail, TaskReadView } from "../api/types.ts";
import { DeliveryPanel } from "./delivery-panel.tsx";
import { tr } from "./i18n.js";
import { reasonText, statusWord, stepName } from "./names.ts";
import { RunAction, canRerun, type useRunActions } from "./run-actions.tsx";

const pad = (n: number) => String(n).padStart(2, "0");
const clock = (ms: number) => {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
};

type Props = {
  client: OlympusClient;
  projectId: string | null;
  runId: string;
  task: TaskReadView;
  latestRunId: string | null;
  detail: RunDetail | null;
  attempts: AttemptView[];
  artifacts: ArtifactView[];
  failures: number;
  lastOkAt: number | null;
  stale: boolean;
  banner: ReturnType<typeof runBanner>;
  actions: ReturnType<typeof useRunActions>;
  observer: boolean;
};

export function RunPanel({
  client,
  projectId,
  runId,
  task,
  latestRunId,
  detail,
  attempts,
  artifacts,
  failures,
  lastOkAt,
  stale,
  banner,
  actions,
  observer,
}: Props) {
  const status = detail?.run.status ?? null;
  return (
    <div className="poc-panel poc-panel-stack">
      <div className="run-head">
        <h3>{tr("Latest run", "Останній запуск")}</h3>
        {projectId && (
          <div className="poc-row">
            <a className="btn" href={`#poc/${projectId}/run/${runId}`}>
              {tr("Open graph", "Відкрити граф")}
            </a>
            {(status === "running" || status === "blocked") && (
              <RunAction
                label={tr("Cancel run", "Скасувати запуск")}
                observer={observer}
                onPress={() =>
                  void actions.act(() => client.cancelRun(projectId, runId, "Cancelled from the portal"))
                }
              />
            )}
          </div>
        )}
      </div>
      {banner && (
        <div role="alert">
          {tr("Run blocked", "Запуск заблоковано")}: {reasonText(banner.reason)}
        </div>
      )}
      {failures > 0 && <div role="status">{tr("Reconnecting to Olympus core…", "Перепідключення до Olympus core…")}</div>}
      {actions.error && <div role="alert">{actions.error}</div>}
      {stale && lastOkAt !== null && (
        <p className="poc-muted">
          {tr("Stale", "Застарілі")} · {tr("last update", "останнє оновлення")} {clock(lastOkAt)}
        </p>
      )}
      {projectId && <DeliveryPanel key={runId} client={client} projectId={projectId} runId={runId} status={status} />}
      {detail && (
        <>
          <div className="poc-scroll" role="region" aria-label={tr("Run steps", "Кроки запуску")} tabIndex={0}>
            <table>
              <thead>
                <tr>
                  <th>{tr("Node", "Вузол")}</th>
                  <th>{tr("Kind", "Тип")}</th>
                  <th>{tr("Iteration", "Ітерація")}</th>
                  <th>{tr("Status", "Статус")}</th>
                  <th>{tr("Reason", "Причина")}</th>
                  <th>{tr("Actions", "Дії")}</th>
                </tr>
              </thead>
              <tbody>
                {detail.steps.map((s) => (
                  <tr key={s.id}>
                    <td>{stepName(s.node_key)} </td>
                    <td>{s.node_kind} </td>
                    <td>{s.iteration} </td>
                    <td>{statusWord(s.status)} </td>
                    <td>{s.status_reason ? reasonText(s.status_reason) : "—"}</td>
                    <td>
                      {projectId &&
                        detail.run.id === latestRunId &&
                        task.state !== "cancelled" &&
                        canRerun(detail.run, s, detail.steps) && (
                        <RunAction
                          label={`${tr("Rerun", "Перезапустити")} ${stepName(s.node_key)}`}
                          observer={observer}
                          onPress={() =>
                            void actions.act(() => client.rerunFromStep(projectId, runId, s.node_key))
                          }
                        />
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="run-history">
            <section>
              <h3>{tr("Attempts", "Спроби")}</h3>
              <ul tabIndex={0}>
                {attempts.map((a) => (
                  <li key={a.id}>
                    {stepName(a.node_key)} #{a.attempt_no} {statusWord(a.status)}
                  </li>
                ))}
              </ul>
            </section>
            <section>
              <h3>{tr("Artifacts", "Артефакти")}</h3>
              <ul tabIndex={0}>
                {artifacts.map((a) => (
                  <li key={a.id}>
                    <a href={client.artifactUrl(a.project_id, a.id)} download>
                      {a.name}
                    </a>{" "}
                    {a.size_bytes} B · {a.sha256.slice(0, 12)}
                  </li>
                ))}
              </ul>
            </section>
          </div>
        </>
      )}
    </div>
  );
}
