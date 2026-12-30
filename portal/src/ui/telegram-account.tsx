import { Button } from "@heroui/react";
import { useEffect, useMemo, useState } from "react";
import {
  confirmBinding,
  createClient,
  createLinkCode,
  getBinding,
  getPause,
  getPreferences,
  resumeAll,
  revokeBinding,
  savePreferences,
  type OlympusClient,
} from "../api/client.ts";
import { classify } from "../api/outcome.ts";
import { POLL_INTERVAL_MS, backoffMs } from "../api/poll.ts";
import type { BindingStatus, BotPreferences, LinkCode, TelegramBinding } from "../api/types.ts";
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

const HEALTH: Record<string, () => string> = {
  unknown: () => tr("the bot has not connected yet", "бот ще не підключався"),
  ok: () => tr("connected", "підключено"),
  degraded: () => tr("not working properly", "працює з помилками"),
  unavailable: () => tr("not available", "недоступний"),
};
const REASONS: Record<string, () => string> = {
  foreign_webhook: () => tr("another webhook is set on the bot", "на боті встановлено сторонній webhook"),
  blocked_by_user: () => tr("the bot is blocked in Telegram", "бота заблоковано в Telegram"),
  polling_conflict: () => tr("another copy of the bot is reading its messages", "повідомлення бота читає ще одна його копія"),
  telegram_unreachable: () => tr("Telegram cannot be reached", "немає звʼязку з Telegram"),
};
const channelText = (state: string, reason?: string | null) => {
  const health = HEALTH[state]?.() ?? state;
  const why = reason ? (REASONS[reason]?.() ?? reason) : null;
  return `${tr("Channel", "Канал")}: ${health}${why ? ` (${why})` : ""}`;
};

// Browsers still list these old names, and PostgreSQL may not know them.
const RENAMED: Record<string, string> = {
  "Africa/Asmera": "Africa/Asmara",
  "America/Godthab": "America/Nuuk",
  "Asia/Calcutta": "Asia/Kolkata",
  "Asia/Katmandu": "Asia/Kathmandu",
  "Asia/Rangoon": "Asia/Yangon",
  "Asia/Saigon": "Asia/Ho_Chi_Minh",
  "Atlantic/Faeroe": "Atlantic/Faroe",
  "Europe/Kiev": "Europe/Kyiv",
  "Pacific/Enderbury": "Pacific/Kanton",
};

// Every zone the browser knows; `current` stays selectable even when the browser does not list it.
const zones = (current: string) => {
  const known = Intl.supportedValuesOf("timeZone").map((zone) => RENAMED[zone] ?? zone);
  return [...new Set(["UTC", "Europe/Kyiv", current, ...known])].filter(Boolean).sort();
};

function LinkSteps() {
  const steps = [
    tr("Create a link code. It works for 10 minutes.", "Створіть код привʼязки. Він діє 10 хвилин."),
    tr("Open your Olympus bot in Telegram and send it the /start message shown with the code.", "Відкрийте свого бота Olympus у Telegram і надішліть йому повідомлення /start, показане з кодом."),
    tr("Come back here and confirm the link.", "Поверніться сюди й підтвердіть звʼязок."),
  ];
  return (
    <ol className="hint telegram-steps" aria-label={tr("How to link Telegram", "Як привʼязати Telegram")}>
      {steps.map((step) => (
        <li key={step}>{step}</li>
      ))}
    </ol>
  );
}

function Code({ code }: { code: LinkCode }) {
  return (
    <div className="telegram-panel">
      <code data-testid="link-code">{code.code}</code>
      <p>
        {tr("Send the bot this message:", "Надішліть боту це повідомлення:")} <code>/start {code.code}</code>
      </p>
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

const TIME_FIELDS = [
  ["quiet_start", "Quiet hours start", "Початок тиші"],
  ["quiet_end", "Quiet hours end", "Кінець тиші"],
  ["digest_time", "Digest time", "Час підсумку"],
] as const;

/** The bot's language, quiet hours, digest time and zone, and the resume of a Telegram pause. */
function BotSettings({ client }: { client: OlympusClient }) {
  const [form, setForm] = useState<BotPreferences | null>(null);
  const [paused, setPaused] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let stopped = false;
    const load = async () => {
      try {
        const [preferences, pause] = await Promise.all([getPreferences(client), getPause(client)]);
        if (stopped) return;
        setForm(preferences);
        setPaused(pause.paused);
      } catch {
        if (!stopped) setFailed(true);
      }
    };
    void load();
    return () => {
      stopped = true;
    };
  }, [client]);

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    setFailed(false);
    try {
      await action();
    } catch {
      setFailed(true);
    }
    setBusy(false);
  };
  const set = (field: keyof BotPreferences, value: string) =>
    setForm((current) => (current ? { ...current, [field]: value } : current));

  return (
    <div className="telegram-panel">
      <h3>{tr("Bot settings", "Налаштування бота")}</h3>
      {failed && <div role="alert">{tr("The action failed", "Дію не виконано")}</div>}
      {form && (
        <>
          <div className="telegram-fields">
            <label>
              <span>{tr("Bot language", "Мова бота")}</span>
              <select
                aria-label={tr("Bot language", "Мова бота")}
                value={form.locale}
                onChange={(e) => set("locale", e.target.value)}
              >
                <option value="en">English</option>
                <option value="uk">Українська</option>
              </select>
            </label>
            <label>
              <span>{tr("Time zone", "Часовий пояс")}</span>
              <select
                aria-label={tr("Time zone", "Часовий пояс")}
                value={form.timezone}
                onChange={(e) => set("timezone", e.target.value)}
              >
                {zones(form.timezone).map((zone) => (
                  <option key={zone} value={zone}>
                    {zone}
                  </option>
                ))}
              </select>
            </label>
          </div>
          <div className="telegram-fields telegram-times">
            {TIME_FIELDS.map(([field, en, uk]) => (
              <label key={field}>
                <span>{tr(en, uk)}</span>
                <input type="time" value={form[field]} onChange={(e) => set(field, e.target.value)} />
              </label>
            ))}
          </div>
          <p className="hint">
            {tr(
              "Times are in the chosen time zone. During quiet hours the bot holds back low-priority messages; incidents still arrive. The daily summary comes at the digest time, or when quiet hours end if that time falls inside them.",
              "Час вказано в обраному часовому поясі. У тихі години бот притримує неважливі повідомлення; інциденти все одно надходять. Щоденний звіт надходить у час підсумку, а якщо він припадає на тихі години, то після їх завершення.",
            )}
          </p>
        </>
      )}
      {(form || paused) && (
        <div className="telegram-row">
          {form && (
            <Button
              className="btn"
              isDisabled={busy}
              onPress={() => void run(async () => setForm(await savePreferences(client, form)))}
            >
              {tr("Save settings", "Зберегти налаштування")}
            </Button>
          )}
          {paused && (
          <Button
            className="btn"
            isDisabled={busy}
            onPress={() =>
              void run(async () => {
                await resumeAll(client);
                setPaused(false);
              })
            }
          >
            {tr("Resume all work", "Відновити всю роботу")}
          </Button>
          )}
        </div>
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
        <div className="telegram-panel">
          <div className="telegram-row telegram-status">
            <p>{channelText(view.status.channel.state, view.status.channel.reason)}</p>
            <Button className="btn" onPress={reload}>
              {tr("Refresh", "Оновити")}
            </Button>
          </div>
          {live ? (
            linked(live)
          ) : (
            <>
              <p>{tr("No Telegram link", "Telegram не привʼязано")}</p>
              <LinkSteps />
              {view.status.channel.state === "unknown" && (
                <p className="hint warn">
                  {tr(
                    "The bot is not running for this Olympus yet, so a link code will not work until the bot connects.",
                    "Бот для цього Olympus ще не запущений, тому код привʼязки не спрацює, доки бот не підключиться.",
                  )}
                </p>
              )}
              <div className="telegram-row">
                {action(tr("Create link code", "Створити код привʼязки"), async () =>
                  setCode(await createLinkCode(client)),
                )}
              </div>
              {code && <Code code={code} />}
            </>
          )}
        </div>
        <BotSettings client={client} />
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
      <h2 id="telegram-title">{tr("Telegram account", "Обліковий запис Telegram")}</h2>
      {view.state === "ready" && view.reconnecting && (
        <div role="status">{tr("Reconnecting to Olympus core…", "Перепідключення до Olympus core…")}</div>
      )}
      {failed && <div role="alert">{tr("The action failed", "Дію не виконано")}</div>}
      {body}
    </section>
  );
}
