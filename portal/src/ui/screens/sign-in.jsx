// Sign-in for both modes; the core mode adds the owner claim.
import React, { useEffect, useRef, useState } from "react";
import { Button } from "@heroui/react";
import { ArrowRight, Code2, ListChecks, ScanEye, ShieldCheck, UploadCloud } from "lucide-react";
import { t as tx, tr, language } from "../i18n.js";
import { Language } from "../panels.jsx";
import { ApiError } from "../../api/client.ts";

const claimError = (err) => {
  const code = err instanceof ApiError ? err.code : "";
  if (code === "claim_not_allowed")
    return tr("This account is not allowed to claim the owner.", "Цей обліковий запис не може стати власником.");
  if (code === "owner_already_claimed") return tr("The owner is already claimed.", "Власника вже призначено.");
  return tr("Could not claim the owner.", "Не вдалося стати власником.");
};

export function SignIn({ source, state, config, msg, login, claim, logout, retry, updateLang }) {
  const [failure, setFailure] = useState(null);
  const [busy, setBusy] = useState(false);
  const takeOwnership = async () => {
    setBusy(true);
    setFailure(null);
    try {
      await claim();
    } catch (err) {
      setFailure(() => () => claimError(err));
    }
    setBusy(false);
  };
  return (
    <main className="login">
      <div className="loginart">
        <div className="kicker">
          <i /> HELIOS WORKSPACE
        </div>
        <h1>
          Olympus
        </h1>
        <p>{tx("Твої проєкти від беклогу до production.")}</p>
        <ol
          className="logintrack"
          aria-label={tr("Workflow stages", "Етапи розробки")}
        >
          {[ListChecks, Code2, ScanEye, UploadCloud].map((Icon, i) => (
            <li key={i}>
              <span className="stage-symbol">
                <Icon size={20} strokeWidth={1.75} aria-hidden="true" />
              </span>
              <span className="stage-caption">
                {tx(["Аналіз", "Розробка", "Oracle", "Staging"][i])}
              </span>
            </li>
          ))}
        </ol>
      </div>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (source.kind === "core") return;
          const f = new FormData(e.target);
          login({ user: f.get("user"), pass: f.get("pass") });
        }}
      >
        <div className="login-toolbar">
          <span className="symbol-square">
            <ShieldCheck size={21} />
          </span>
          <Language update={updateLang} />
        </div>
        <div className="login-heading">
          <h2>{tx("Вхід до порталу")}</h2>
          <p>
            {source.kind === "core"
              ? tr("Sign in to Olympus core", "Увійдіть в Olympus core")
              : tx("Демонстраційний вхід у Helios")}
          </p>
        </div>
        {source.kind === "core" ? (
          state === "signedOut" ? (
            <a className="btn primary" href={`/api/v1/auth/login?return_to=${encodeURIComponent(`/${location.hash}`)}`}>
              {tr("Sign in", "Увійти")}
            </a>
          ) : state === "unclaimed" ? (
            <>
              {failure && (
                <p role="alert" className="error">
                  {failure()}
                </p>
              )}
              <Button className="btn primary" isDisabled={busy} onPress={() => void takeOwnership()}>
                {tr("Claim owner", "Стати власником")}
              </Button>
              <Button className="btn" isDisabled={busy} onPress={() => void logout()}>
                {tr("Sign out", "Вийти")}
              </Button>
              {msg && (
                <p role="alert" className="error">
                  {tx(msg)}
                </p>
              )}
            </>
          ) : state !== "error" ? (
            <p role="status">{tr("Loading from Olympus core", "Завантаження з Olympus core")}</p>
          ) : (
            <>
              <p role="alert" className="error">
                {tr("Olympus core error", "Помилка Olympus core")}
              </p>
              <Button className="btn" onPress={() => void retry()}>
                {tr("Retry", "Повторити")}
              </Button>
            </>
          )
        ) : (
          <>
            {config.clientId && (
              <GoogleLogin
                config={config}
                onToken={(credential) => login({ credential })}
              />
            )}
            {config.demo && (
              <div className="form-stack login-fields">
                <label>
                  {" "}
                  {tx("Логін")}{" "}
                  <input
                    name="user"
                    defaultValue="demo"
                    autoComplete="username"
                    required
                  />
                </label>
                <label>
                  {" "}
                  {tx("Пароль")}{" "}
                  <input
                    name="pass"
                    defaultValue="flux-demo"
                    autoComplete="current-password"
                    type="password"
                    required
                  />
                </label>

                <button className="btn primary">
                  {tx("Увійти")} <ArrowRight size={16} />
                </button>
                <div className="demo-access">
                  <small>{tr("Demo access", "Демодоступ")}</small>
                  <div>
                    <span>
                      {tr("Admin", "Адмін")} <code>demo</code>
                    </span>
                    <span>
                      {tr("Reader", "Читач")} <code>reader</code>
                    </span>
                  </div>
                  <div>
                    <span>
                      {tx("Пароль")} <code>flux-demo</code>
                    </span>
                  </div>
                </div>
              </div>
            )}
            {msg && (
              <p role="alert" className="error">
                {tx(msg)}
              </p>
            )}
          </>
        )}
      </form>
    </main>
  );
}
function GoogleLogin({ config, onToken }) {
  const ref = useRef(null),
    cb = useRef(onToken);
  cb.current = onToken;
  const [error, setError] = useState(false);
  useEffect(() => {
    if (!config.clientId) return;
    let alive = true;
    const render = () => {
      if (!alive) return;
      window.google.accounts.id.initialize({
        client_id: config.clientId,
        nonce: config.nonce,
        callback: (r) => cb.current(r.credential),
      });
      window.google.accounts.id.renderButton(ref.current, {
        theme: "filled_black",
        size: "large",
        locale: language(),
      });
    };
    const script = document.createElement("script");
    script.src = "https://accounts.google.com/gsi/client";
    script.onload = render;
    script.onerror = () => setError(true);
    document.head.appendChild(script);
    return () => {
      alive = false;
      script.remove();
    };
  }, [config.clientId, config.nonce, language()]);
  return (
    <div ref={ref}>
      {!config.clientId ? (
        <small>
          {tr(
            "Google sign-in is not configured for this local demo.",
            "Вхід Google ще не налаштовано для цього демо.",
          )}
        </small>
      ) : error ? (
        <small>
          {tr(
            "Google sign-in could not load. Reload to retry.",
            "Не вдалося завантажити Google. Онови сторінку.",
          )}
        </small>
      ) : null}
    </div>
  );
}
