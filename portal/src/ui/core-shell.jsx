// The portal when the Olympus core serves it: there is no Node demo server, so it signs in through `/api/v1`.
import React, { useCallback, useEffect, useMemo, useState } from "react";
import { Button } from "@heroui/react";
import { Inbox, LogOut, Menu, Orbit, Send, ShieldCheck, Workflow, X } from "lucide-react";
import { ApiError, createClient } from "../api/client.ts";
import { classify } from "../api/outcome.ts";
import { language, setLanguage, tr } from "./i18n.js";
import { Language } from "./panels.jsx";
import { PocRun } from "./poc-run.tsx";
import { RunGraphPage } from "./run-graph.tsx";
import { DecisionInbox } from "./decision-inbox.tsx";
import { TelegramAccount } from "./telegram-account.tsx";
import { ApprovalPage } from "./approval.tsx";

// A malformed escape stays as typed: the API then answers that there is no such item.
export const inboxItemId = (segment) => {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
};

const nav = [
  ["poc", "Rust run", "Запуск у Rust", Orbit],
  ["inbox", "Inbox", "Вхідні", Inbox],
  ["telegram", "Telegram", "Telegram", Send],
];

const claimError = (err) => {
  const code = err instanceof ApiError ? err.code : "";
  if (code === "claim_not_allowed")
    return tr("This account is not allowed to claim the owner.", "Цей обліковий запис не може стати власником.");
  if (code === "owner_already_claimed") return tr("The owner is already claimed.", "Власника вже призначено.");
  return tr("Could not claim the owner.", "Не вдалося стати власником.");
};

export function CoreShell({ onLanguage }) {
  const client = useMemo(() => createClient(), []);
  // null while loading, then "signedOut", "error" or the session.
  const [session, setSession] = useState(null);
  const [route, setRoute] = useState(location.hash.slice(1));
  const [, setLocale] = useState(language());
  const [menu, setMenu] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(null);

  const load = useCallback(async () => {
    try {
      setSession(await client.session());
    } catch (err) {
      setSession(classify(err) === "unauthenticated" ? "signedOut" : "error");
    }
  }, [client]);

  useEffect(() => {
    void load();
    const onHash = () => {
      setRoute(location.hash.slice(1));
      setMenu(false);
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [load]);

  const updateLanguage = (value) => {
    setLanguage(value);
    setLocale(value);
    onLanguage(value);
  };

  const run = async (action, message) => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (err) {
      setError(() => () => message(err));
    }
    setBusy(false);
  };
  const claim = () =>
    run(async () => {
      await client.claimOwner();
      await load();
    }, claimError);
  const logout = () =>
    run(
      async () => {
        try {
          await client.logout();
        } catch (err) {
          if (classify(err) !== "unauthenticated") throw err;
        }
        setSession("signedOut");
      },
      () => tr("Could not sign out.", "Не вдалося вийти."),
    );
  const alert = error && (
    <p role="alert" className="error">
      {error()}
    </p>
  );

  if (session === null) return null;
  if (session?.state !== "member")
    return (
      <main className="login">
        <form onSubmit={(e) => e.preventDefault()}>
          <div className="login-toolbar">
            <span className="symbol-square">
              <ShieldCheck size={21} />
            </span>
            <Language update={updateLanguage} />
          </div>
          <div className="login-heading">
            <h2>Olympus</h2>
            <p>{tr("Sign in to Olympus core", "Увійдіть в Olympus core")}</p>
          </div>
          {session === "signedOut" ? (
            <a className="btn primary" href={`/api/v1/auth/login?return_to=${encodeURIComponent(`/${location.hash}`)}`}>
              {tr("Sign in", "Увійти")}
            </a>
          ) : session === "error" ? (
            <>
              <p role="alert" className="error">
                {tr("Olympus core error", "Помилка Olympus core")}
              </p>
              <Button className="btn" onPress={() => void load()}>
                {tr("Retry", "Повторити")}
              </Button>
            </>
          ) : (
            <>
              {alert}
              <Button className="btn primary" isDisabled={busy} onPress={() => void claim()}>
                {tr("Claim owner", "Стати власником")}
              </Button>
              <Button className="btn" isDisabled={busy} onPress={() => void logout()}>
                {tr("Sign out", "Вийти")}
              </Button>
            </>
          )}
        </form>
      </main>
    );

  const [page, scopeId, eventId, nodeKey] = route.split("/");
  const current = ["inbox", "telegram", "approval"].includes(page) ? page : "poc";
  const { display_name: name, role } = session.member;
  return (
    <div className="shell" data-role={role}>
      <aside className={menu ? "shown" : ""}>
        <div className="brand">
          <div className="brandmark">
            <Workflow />
          </div>
          Olympus
          <button className="mobile" aria-label={tr("Close menu", "Закрити меню")} onClick={() => setMenu(false)}>
            <X />
          </button>
        </div>
        <nav>
          {nav.map(([id, en, uk, Icon]) => (
            <a
              key={id}
              href={"#" + id}
              className={current === id ? "sel" : ""}
              aria-current={current === id ? "page" : undefined}
            >
              <Icon size={17} />
              {tr(en, uk)}
            </a>
          ))}
        </nav>
        <footer>
          <span className="avatar">{name.slice(0, 2).toUpperCase()}</span>
          <div>
            {name}
            <small>{role}</small>
          </div>
          <button
            aria-label={tr("Sign out", "Вийти")}
            title={tr("Sign out", "Вийти")}
            disabled={busy}
            onClick={() => void logout()}
          >
            <LogOut size={16} />
          </button>
        </footer>
      </aside>
      <main className="main">
        <header>
          <button className="mobile" aria-label={tr("Menu", "Меню")} onClick={() => setMenu(true)}>
            <Menu />
          </button>
          <span className="headright end">
            <Language update={updateLanguage} />
          </span>
        </header>
        <div className="content">
          {alert}
          {current === "inbox" && (
            <DecisionInbox key={scopeId ?? "list"} itemId={scopeId ? inboxItemId(scopeId) : null} />
          )}
          {current === "telegram" && <TelegramAccount />}
          {current === "approval" && (
            <ApprovalPage key={route} projectId={scopeId} runId={eventId} nodeKey={nodeKey} />
          )}
          {current === "poc" &&
            (eventId === "run" ? (
              <RunGraphPage key={nodeKey} projectId={scopeId} runId={nodeKey} />
            ) : (
              <PocRun />
            ))}
        </div>
      </main>
    </div>
  );
}
