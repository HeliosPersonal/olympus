import React from "react";
import { KeyRound, Layers3, ShieldCheck } from "lucide-react";
import { language, t, tr } from "../i18n.js";
import { Language } from "../panels.jsx";
import { Members } from "./members.jsx";

export function Access({ source, actions, admin, busy, data, account, logout, updateLang, prefs, setPrefs }) {
  return (
    <>
      <Account
        core={source.kind === "core"}
        session={data?.session}
        {...{ account, logout, updateLang, prefs, setPrefs }}
      />
      {source.kind === "core" && <Members {...{ source, actions, admin, busy, data }} />}
    </>
  );
}
const when = (value) =>
  value ? new Date(value).toLocaleString(language() === "uk" ? "uk-UA" : "en-GB") : "—";
/** The core knows an owner and observers; the demo has its own two accounts. */
const roles = (core) =>
  core
    ? { admin: tr("Owner", "Власник"), reader: tr("Observer", "Спостерігач") }
    : { admin: tr("Administrator", "Адміністратор"), reader: tr("Reader", "Спостерігач") };
function Account({ core, session, account, logout, updateLang, prefs, setPrefs }) {
  const role = roles(core);
  return (
    <>
      <div className="gridcards">
        <section>
          <ShieldCheck />
          <small>{tr("SIGNED IN AS", "ОБЛІКОВИЙ ЗАПИС")}</small>
          <h2>{account.name}</h2>
          <p>
            {core
              ? tr("Signed in through Keycloak.", "Вхід виконано через Keycloak.")
              : account.email ||
                tr("Local demonstration account", "Локальний демоакаунт")}
          </p>
          <dl>
            <dt>{tr("Role", "Роль")}</dt>
            <dd>
              {account.role === "admin" ? role.admin : role.reader}
            </dd>
            <dt>{tr("Identity provider", "Провайдер входу")}</dt>
            <dd>{account.provider}</dd>
            {core && (
              <>
                <dt>{tr("Session ends", "Сесія завершується")}</dt>
                <dd>{when(session?.expiresAt)}</dd>
              </>
            )}
          </dl>
          <button className="btn" onClick={logout}>
            {t("Вийти")}
          </button>
        </section>
        <section>
          <Layers3 />
          <h2>{tr("Personal preferences", "Особисті налаштування")}</h2>
          <p>
            {core
              ? tr(
                  "Motion and row density are saved in this browser for your account. The language is also used by the Telegram bot.",
                  "Анімація та щільність рядків зберігаються у цьому браузері для твого акаунту. Мову також використовує Telegram-бот.",
                )
              : tr(
                  "Saved on this browser for your account.",
                  "Зберігаються у цьому браузері для твого акаунту.",
                )}
          </p>
          <Language update={updateLang} />
          <label>
            {tr("Motion", "Анімація")}
            <select
              value={prefs.motion || "system"}
              onChange={(e) => setPrefs({ ...prefs, motion: e.target.value })}
            >
              <option value="system">
                {tr("Follow device", "Як на пристрої")}
              </option>
              <option value="reduced">
                {tr("Reduced motion", "Зменшений рух")}
              </option>
            </select>
          </label>
          <label>
            {tr("Row density", "Щільність рядків")}
            <select
              value={prefs.density || "comfortable"}
              onChange={(e) => setPrefs({ ...prefs, density: e.target.value })}
            >
              <option value="comfortable">
                {tr("Comfortable", "Простора")}
              </option>
              <option value="compact">{tr("Compact", "Компактна")}</option>
            </select>
          </label>
        </section>
      </div>
      <section className="pad">
        <KeyRound />
        <h2>{tr("Workspace permissions", "Права у просторі")}</h2>
        {core && (
          <p>
            {tr(
              "The owner manages the workspace. An observer only reads the projects the owner grants.",
              "Власник керує простором. Спостерігач лише читає проєкти, які йому надав власник.",
            )}
          </p>
        )}
        <table>
          <thead>
            <tr>
              <th>{tr("Capability", "Можливість")}</th>
              <th>{core ? role.admin : "Admin"}</th>
              <th>{core ? role.reader : "Reader"}</th>
            </tr>
          </thead>
          <tbody>
            {[
              [
                "Explore tasks, metrics and audit",
                "Перегляд задач, метрик та аудиту",
              ],
              [
                "Create tasks and configure workflows",
                "Створення задач та конфігурація workflow",
              ],
              [
                "Run agents and approve releases",
                "Запуск агентів і погодження релізів",
              ],
            ].map(([en, uk], i) => (
              <tr key={en}>
                <td>{tr(en, uk)}</td>
                <td>✓</td>
                <td>{i ? "—" : "✓"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
    </>
  );
}
