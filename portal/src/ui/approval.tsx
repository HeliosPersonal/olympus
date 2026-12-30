import { Button } from "@heroui/react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { ApiError, approveRelease, createClient, getApproval } from "../api/client.ts";
import { classify } from "../api/outcome.ts";
import type { ApprovalState, ApprovalView } from "../api/types.ts";
import { language, tr } from "./i18n.js";
import { reasonText } from "./names.ts";
import { ProvenanceBanner } from "./provenance-banner.tsx";
import "../styles/poc-run.css";
import "../styles/approval.css";

const STATES: Record<ApprovalState, () => string> = {
  ready_for_approval: () => tr("Ready for approval", "Готово до погодження"),
  approved: () => tr("Approved, deploying", "Погоджено, розгортається"),
  deploying: () => tr("Approved, deploying", "Погоджено, розгортається"),
  deployed: () => tr("Deployed", "Розгорнуто"),
  blocked: () => tr("Blocked", "Заблоковано"),
  rejected: () => tr("Rejected", "Відхилено"),
  expired: () => tr("Expired", "Термін минув"),
  revoked: () => tr("Revoked", "Відкликано"),
  superseded: () => tr("Superseded", "Замінено новішим"),
  deploy_failed: () => tr("Deploy failed", "Розгортання не вдалося"),
};

type Failure = "unauthenticated" | "reauth" | "not_found" | "denied" | "error";

function failureOf(err: unknown): Failure {
  if (err instanceof ApiError && err.code === "reauth_required") return "reauth";
  if (err instanceof ApiError && err.status === 404) return "not_found";
  const outcome = classify(err);
  return outcome === "unauthenticated" || outcome === "denied" ? outcome : "error";
}

const shortDigest = (digest: string) => digest.replace("sha256:", "").slice(0, 12);

/** The page on which the owner approves one production candidate or rollback. It writes only on the button. */
export function ApprovalPage({ projectId, runId, nodeKey }: { projectId: string; runId: string; nodeKey: string }) {
  const client = useMemo(() => createClient(), []);
  const [view, setView] = useState<ApprovalView | null>(null);
  const [observer, setObserver] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [sending, setSending] = useState(false);

  const load = useCallback(async () => {
    const [session, found] = await Promise.all([client.session(), getApproval(client, projectId, runId, nodeKey)]);
    setObserver(session.state === "member" && session.member.role === "observer");
    setView(found);
  }, [client, projectId, runId, nodeKey]);

  useEffect(() => {
    load().catch((err) => setFailure(failureOf(err)));
  }, [load]);

  async function approve() {
    if (observer || sending || !view?.subject) return;
    setSending(true);
    setFailure(null);
    try {
      await approveRelease(client, projectId, runId, nodeKey, view.subject);
    } catch (err) {
      setFailure(failureOf(err));
    }
    // What the core holds now, whether or not it accepted the decision.
    await load().catch((err) => setFailure(failureOf(err)));
    setSending(false);
  }

  const back = encodeURIComponent(`/#approval/${projectId}/${runId}/${nodeKey}`);
  return (
    <section className="poc-run approval-page">
      {failure === "unauthenticated" && (
        <div className="poc-panel">
          <p>{tr("Sign in to Olympus core", "Увійдіть в Olympus core")}</p>
          <a className="btn primary" href={`/api/v1/auth/login?return_to=${back}`}>
            {tr("Sign in", "Sign in")}
          </a>
        </div>
      )}
      {failure === "reauth" && (
        <div className="poc-panel" role="alert">
          <a href={`/api/v1/auth/login?reauth=1&return_to=${back}`}>
            {tr("Sign in again to approve", "Увійдіть ще раз, щоб погодити")}
          </a>
        </div>
      )}
      {failure === "not_found" && <div role="alert">{tr("Approval not found", "Погодження не знайдено")}</div>}
      {failure === "denied" && <div role="alert">{tr("Access denied", "Доступ заборонено")}</div>}
      {failure === "error" && (
        <div role="alert">{tr("Olympus core refused the request", "Olympus core відхилив запит")}</div>
      )}
      {!view && !failure && <div role="status">{tr("Loading from Olympus core", "Завантаження з Olympus core")}</div>}
      {view && (
        <div className="poc-panel">
          <ProvenanceBanner client={client} projectId={projectId} runId={runId} changes={view.state} />
          <span data-testid="approval-state" className={`approval-state approval-state--${view.state}`}>
            {STATES[view.state]()}
          </span>
          {view.subject && (
            <dl className="approval-subject">
              <dt>{tr("Target", "Ціль")}</dt>
              <dd>{view.subject.target}</dd>
              {view.rollback && (
                <>
                  <dt>{tr("From image", "З образу")}</dt>
                  <dd>{shortDigest(view.rollback.from_digest)}</dd>
                </>
              )}
              <dt>{tr("Image digest", "Дайджест образу")}</dt>
              <dd>{shortDigest(view.subject.image_digest)}</dd>
              <dt>{tr("Source commit", "Коміт")}</dt>
              <dd>{view.subject.source_sha}</dd>
              {view.rollback && (
                <>
                  <dt>{tr("Migrations added since", "Додано міграцій відтоді")}</dt>
                  <dd>{view.rollback.migrations_added}</dd>
                  <dt>{tr("Infisical compatible", "Сумісний з Infisical")}</dt>
                  <dd>{view.rollback.infisical_compatible ? tr("yes", "так") : tr("no", "ні")}</dd>
                </>
              )}
              {view.expires_at && (
                <>
                  <dt>{tr("Approval expires", "Погодження діє до")}</dt>
                  <dd>{new Date(view.expires_at).toLocaleString(language())}</dd>
                </>
              )}
            </dl>
          )}
          {view.verdict && view.verdict.reasons.length > 0 && (
            <ul>
              {view.verdict.reasons.map((reason) => (
                <li key={reason}>{reasonText(reason)}</li>
              ))}
            </ul>
          )}
          {view.state === "ready_for_approval" && (
            <div className="poc-row">
              <Button
                className="btn primary"
                aria-disabled={observer ? "true" : undefined}
                isPending={sending}
                onPress={() => void approve()}
              >
                {view.rollback
                  ? tr("Approve production rollback", "Погодити відкат у production")
                  : tr("Approve production deploy", "Погодити розгортання в production")}
              </Button>
              {observer && (
                <span className="poc-muted">
                  {tr("Read-only access: observers cannot approve", "Лише читання: спостерігачі не можуть погоджувати")}
                </span>
              )}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
