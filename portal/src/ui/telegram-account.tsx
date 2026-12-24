import { Button } from "@heroui/react";
import { useEffect, useMemo, useState } from "react";
import { confirmBinding, createClient, createLinkCode, getBinding, revokeBinding } from "../api/client.ts";
import { classify } from "../api/outcome.ts";
import { POLL_INTERVAL_MS, backoffMs } from "../api/poll.ts";
import type { BindingStatus, LinkCode, TelegramBinding } from "../api/types.ts";
import { language, tr } from "./i18n.js";
import "../styles/telegram-account.css";

const LOGIN = "/api/v1/auth/login?return_to=%2F%23telegram";

type View =
  | { state: "loading" | "unauthenticated" | "denied" | "error"; status?: undefined }
  | { state: "ready"; status: BindingStatus; reconnecting?: boolean };

function refusal(err: unknown): View {
  const outcome = classify(err);
  return { state: outcome === "unauthenticated" || outcome === "denied" ? outcome : "error" };
}

/** Reads the binding and polls it, as the decision inbox does. `reload` starts again. */
function useBinding() {
  const client = useMemo(() => createClient(), []);
  const [view, setView] = useState<View>({ state: "loading" });
  const [epoch, setEpoch] = useState(0);
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let misses = 0;
    const poll = async () => {
      try {
        const status = await getBinding(client);
        if (stopped) return;
        misses = 0;
        setView({ state: "ready", status });
      } catch (err) {
        if (stopped) return;
        const failed = refusal(err);
        if (failed.state !== "error") return setView(failed);
        misses += 1;
        setView((shown) => (shown.status ? { ...shown, reconnecting: true } : failed));
      }
      timer = setTimeout(poll, misses > 0 ? backoffMs(misses) : POLL_INTERVAL_MS);
    };
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [client, epoch]);
  return { client, view, reload: () => setEpoch((current) => current + 1) };
}

function Code({ code }: { code: LinkCode }) {
  return (
    <div className="telegram-panel">
      <code data-testid="link-code">{code.code}</code>
      <p>
        {tr("Expires at", "Діє до")} {new Date(code.expires_at).toLocaleTimeString(language())}
      </p>
      {code.start_url && (
        <a href={code.start_url} target="_blank" rel="noreferrer">
          {tr("Open in Telegram", "Відкрити в Telegram")}
        </a>
      )}
    </div>
  );
}

export function TelegramAccount() {
  const { client, view, reload } = useBinding();
  const [code, setCode] = useState<LinkCode | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);

  const live = view.status?.binding?.state === "revoked" ? null : (view.status?.binding ?? null);
  // A code is spent once a binding exists.
  useEffect(() => {
    if (live) setCode(null);
  }, [live?.id]);

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    setFailed(false);
    try {
      await action();
    } catch {
      setFailed(true);
    }
    setBusy(false);
    reload();
  };
  const action = (label: string, work: () => Promise<unknown>) => (
    <Button className="btn" isDisabled={busy} onPress={() => void run(work)}>
      {label}
    </Button>
  );

  const linked = (binding: TelegramBinding) =>
    binding.state === "pending" ? (
      <>
        <p>
          {tr("Pending", "Очікує")}: {binding.telegram_name}
        </p>
        <div className="telegram-row">
          {action(tr("Confirm link", "Підтвердити звʼязок"), () => confirmBinding(client, binding.id))}
          {action(tr("Reject", "Відхилити"), () => revokeBinding(client, binding.id))}
        </div>
      </>
    ) : (
      <>
        <p>
          {tr("Linked to", "Привʼязано до")} {binding.telegram_name}
        </p>
        <div className="telegram-row">{action(tr("Unlink", "Відвʼязати"), () => revokeBinding(client, binding.id))}</div>
      </>
    );

  let body;
  if (view.status) {
    body = (
      <>
        {live ? (
          linked(live)
        ) : (
          <>
            <p>{tr("No Telegram link", "Telegram не привʼязано")}</p>
            <div className="telegram-row">
              {action(tr("Create link code", "Створити код привʼязки"), async () =>
                setCode(await createLinkCode(client)),
              )}
            </div>
            {code && <Code code={code} />}
          </>
        )}
        <p>
          {tr("Channel", "Канал")}: {view.status.channel.state}
        </p>
        <div className="telegram-row">
          <Button className="btn" onPress={reload}>
            {tr("Refresh", "Оновити")}
          </Button>
        </div>
      </>
    );
  } else if (view.state === "loading") {
    body = (
      <div role="status" aria-busy="true">
        {tr("Loading Telegram link", "Завантаження звʼязку з Telegram")}
      </div>
    );
  } else if (view.state === "unauthenticated") {
    body = (
      <div className="telegram-panel">
        <p>{tr("Sign in to Olympus core", "Увійдіть в Olympus core")}</p>
        <a className="btn primary" href={LOGIN}>
          {tr("Sign in", "Sign in")}
        </a>
      </div>
    );
  } else if (view.state === "denied") {
    body = <div role="alert">{tr("Only the owner can link Telegram", "Привʼязати Telegram може лише власник")}</div>;
  } else {
    body = (
      <div className="telegram-row">
        <div role="alert">{tr("Olympus core error", "Помилка Olympus core")}</div>
        <Button className="btn" onPress={reload}>
          {tr("Retry", "Повторити")}
        </Button>
      </div>
    );
  }

  return (
    <section aria-labelledby="telegram-title" className="telegram-account">
      <h2 id="telegram-title">Telegram</h2>
      {view.state === "ready" && view.reconnecting && (
        <div role="status">{tr("Reconnecting to Olympus core…", "Перепідключення до Olympus core…")}</div>
      )}
      {failed && <div role="alert">{tr("The action failed", "Дію не виконано")}</div>}
      {body}
    </section>
  );
}
