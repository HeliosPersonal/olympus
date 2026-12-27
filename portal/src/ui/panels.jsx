import React, { useEffect, useRef, useState } from "react";
import {
  Activity,
  ArrowRight,
  ArrowUpRight,
  BookOpen,
  Bug,
  ChevronRight,
  ClipboardList,
  Compass,
  GitBranch,
  Globe,
  KeyRound,
  Layers3,
  Search,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import { t, tr, language } from "./i18n.js";
export async function api(path, body) {
  const res = await fetch(
    "/api/" + path,
    body === undefined
      ? {}
      : {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        },
  );
  const data = await res.json();
  if (!res.ok) throw Error(data.error || "Request failed");
  return data;
}
export function Language({ update }) {
  return (
    <label className="lang">
      <Globe size={14} aria-hidden="true" />
      <select
        aria-label={tr("Language", "Мова")}
        value={language()}
        onChange={(e) => update(e.target.value)}
      >
        <option value="en">English</option>
        <option value="uk">Українська</option>
      </select>
    </label>
  );
}
export function GoogleLogin({ config, onToken }) {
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
function Dialog({ children, close, label, wide = false }) {
  const ref = useRef(null);
  useEffect(() => {
    const el = ref.current;
    el.showModal();
    el.querySelector("[data-dialog-focus]")?.focus();
    return () => el.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={label}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
      className={"fluxdialog " + (wide ? "wide" : "")}
    >
      <div className="panelhead">
        <h2>{label}</h2>
        <button onClick={close} aria-label={tr("Close", "Закрити")}>
          <X size={18} />
        </button>
      </div>
      {children}
    </dialog>
  );
}
const modes = [
  ["feature", "Feature", "Фіча", Sparkles],
  ["bug", "Bug fix", "Виправлення", Bug],
  ["research", "Discovery", "Дослідження", Compass],
];
export const modeName = (id) => {
  const m = modes.find((m) => m[0] === id) || modes[0];
  return tr(m[1], m[2]);
};
const fields = {
  feature: [
    ["Desired outcome", "Очікуваний результат"],
    ["Acceptance criteria", "Критерії приймання"],
  ],
  bug: [
    ["Steps to reproduce", "Кроки відтворення"],
    ["Expected vs. actual result", "Очікуваний та фактичний результат"],
  ],
  research: [
    ["Research question", "Питання дослідження"],
    ["Evidence to deliver", "Необхідні докази"],
  ],
};
export function TaskForm({ close, create, project, busy }) {
  const [mode, S] = useState("feature"),
    [values, V] = useState({}),
    [error, E] = useState("");
  const set = (k, v) => V({ ...values, [k]: v });
  return (
    <Dialog wide close={close} label={tr("New task", "Нова задача")}>
      <form
        className="dialogbody"
        onSubmit={async (e) => {
          e.preventDefault();
          if (
            !values.title?.trim() ||
            !values[mode + 0]?.trim() ||
            !values[mode + 1]?.trim()
          ) {
            E(
              tr(
                "Complete the brief before saving.",
                "Заповни опис перед збереженням.",
              ),
            );
            return;
          }
          await create({
            title: values.title.trim(),
            mode,
            brief: values[mode + 0].trim(),
            criteria: values[mode + 1].trim(),
            priority: values.priority || "normal",
            budget: Number(values.budget || 2),
          });
        }}
      >
        <small>
          {project.name} / {tr("TASK INTAKE", "НОВА ЗАДАЧА")}
        </small>
        <div className="modegrid">
          {modes.map(([id, en, uk, I]) => (
            <button
              type="button"
              aria-pressed={mode === id}
              key={id}
              onClick={() => S(id)}
            >
              <I size={18} />
              {tr(en, uk)}
            </button>
          ))}
        </div>
        <label>
          {t("Назва")}
          <input
            data-dialog-focus
            required
            maxLength={180}
            value={values.title || ""}
            onChange={(e) => set("title", e.target.value)}
          />
        </label>
        {fields[mode].map(([en, uk], i) => (
          <label key={mode + i}>
            {tr(en, uk)}
            <textarea
              required
              rows={2}
              value={values[mode + i] || ""}
              onChange={(e) => set(mode + i, e.target.value)}
            />
          </label>
        ))}
        <div className="fields">
          <label>
            {tr("Priority", "Пріоритет")}
            <select
              value={values.priority || "normal"}
              onChange={(e) => set("priority", e.target.value)}
            >
              {["low", "normal", "high"].map((k, i) => (
                <option value={k} key={k}>
                  {tr(
                    ["Low", "Normal", "High"][i],
                    ["Низький", "Звичайний", "Високий"][i],
                  )}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t("Бюджет, USD")}
            <input
              type="number"
              step=".001"
              min=".001"
              required
              value={values.budget ?? 2}
              onChange={(e) => set("budget", e.target.value)}
            />
          </label>
        </div>
        <div className="dialogfoot">
          <small>
            {tr(
              "Starts in backlog · no execution costs",
              "Створюється у беклозі · без витрат",
            )}
          </small>
          <button className="btn primary" aria-disabled={busy}>
            {tr("Create task", "Створити задачу")} <ArrowRight size={14} />
          </button>
        </div>
        {error && <p role="alert">{error}</p>}
      </form>
    </Dialog>
  );
}
export function Brief({ task }) {
  if (!task.mode) return null;
  return (
    <section className="pad">
      <small>
        {modeName(task.mode)} · {tr("Priority", "Пріоритет")} /{" "}
        {tr(
          task.priority,
          { low: "низький", normal: "звичайний", high: "високий" }[
            task.priority
          ],
        )}
      </small>
      {fields[task.mode].map(([en, uk], i) => (
        <div key={en}>
          <h3>{tr(en, uk)}</h3>
          <p className="verbatim">{i ? task.criteria : task.brief}</p>
        </div>
      ))}
    </section>
  );
}
export function Switcher({ db, close, select }) {
  const [q, Q] = useState(""),
    [i, I] = useState(0);
  const list = db.tasks.filter((tk) =>
    (
      tk.id +
      " " +
      t(tk.title) +
      " " +
      db.projects.find((p) => p.id === tk.project)?.name
    )
      .toLowerCase()
      .includes(q.toLowerCase()),
  );
  const ref = useRef(null);
  useEffect(() => {
    ref.current?.children[i]?.scrollIntoView({ block: "nearest" });
  }, [i]);
  return (
    <Dialog close={close} label={tr("Switch task", "Перемкнути задачу")}>
      <div
        className="dialogbody"
        onKeyDown={(e) => {
          if (["ArrowDown", "ArrowUp"].includes(e.key)) {
            e.preventDefault();
            I(
              Math.max(
                0,
                Math.min(list.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)),
              ),
            );
          } else if (
            e.key === "Enter" &&
            e.target.tagName === "INPUT" &&
            list[i]
          )
            select(list[i]);
        }}
      >
        <label className="searchbox">
          <Search size={16} />
          <input
            data-dialog-focus
            aria-label={tr("Find across projects", "Пошук у проєктах")}
            placeholder={tr(
              "Search by project, title or ID…",
              "Пошук за проєктом, назвою чи ID…",
            )}
            value={q}
            onChange={(e) => {
              Q(e.target.value);
              I(0);
            }}
          />
        </label>
        <div className="results" ref={ref}>
          {list.map((task, j) => (
            <button
              key={task.id}
              className={"row " + (i === j ? "picked" : "")}
              onClick={() => select(task)}
            >
              <GitBranch size={16} />
              <span className="grow">
                <small>
                  {db.projects.find((p) => p.id === task.project).name} /{" "}
                  {task.id}
                </small>
                <b>{t(task.title)}</b>
              </span>
              <ArrowUpRight size={15} />
            </button>
          ))}
          {!list.length && (
            <p>{tr("No matching tasks", "Нічого не знайдено")}</p>
          )}
        </div>
        <small>↑ ↓ · Enter · Esc</small>
      </div>
    </Dialog>
  );
}
export function Audit({ tasks, taskId, eventId, open, db, project }) {
  const [q, Q] = useState(""),
    [limit, setLimit] = useState(40);
  const events = [
    ...tasks.flatMap((task) => task.log.map((e) => ({ ...e, task }))),
    ...(db.audit || []).filter(
      (e) =>
        e.project === project &&
        !e.label?.startsWith("Integration configured · "),
    ),
  ]
    .filter((e) => !taskId || e.task?.id === taskId)
    .sort((a, b) => b.time - a.time);
  const filtered = events.filter((e) =>
    [e.label, t(e.label), e.task?.id, e.artifact, e.actor]
      .join(" ")
      .toLowerCase()
      .includes(q.trim().toLowerCase()),
  );
  const visible = filtered.slice(0, limit);
  const day = new Intl.DateTimeFormat(language(), {
    weekday: "short",
    day: "numeric",
    month: "short",
    year: "numeric",
  });
  const clock = new Intl.DateTimeFormat(language(), {
    hour: "2-digit",
    minute: "2-digit",
  });
  const selected = events.find((e) => e.id === eventId);
  return (
    <>
      <div className="tools">
        <label className="searchbox">
          <Search size={16} aria-hidden="true" />
          <input
            aria-label={tr("Filter events", "Фільтр подій")}
            placeholder={tr(
              "Filter by task, event or artifact…",
              "Фільтр за задачею, подією чи артефактом…",
            )}
            value={q}
            onChange={(e) => {
              Q(e.target.value);
              setLimit(40);
            }}
          />
        </label>
        {taskId && <a href="#audit">{tr("All events", "Усі події")} ↗</a>}
      </div>
      {selected && (
        <section className="pad evidence">
          <small>{tr("EVENT RECORD", "ЗАПИС АУДИТУ")}</small>
          <h2>{t(selected.label)}</h2>
          <p>
            {selected.id} · {new Date(selected.time).toLocaleString(language())}
          </p>
          <small>
            {t(selected.actor) || tr("Workflow runtime", "Рушій workflow")}
            {selected.from && selected.to && (
              <>
                {" "}
                · {selected.from} → {selected.to}
              </>
            )}
          </small>
          {selected.incident && (
            <a href={"#monitor/" + selected.incident}>{selected.incident} ↗</a>
          )}
          {selected.initiator && (
            <p>
              {tr("Initiated by", "Ініціатор")} · {t(selected.initiator)}
            </p>
          )}
          {selected.task && (
            <button
              className="btn"
              onClick={() => open(selected.task, selected.node)}
            >
              {selected.task.id} / {selected.node || tr("Task", "Задача")} ↗
            </button>
          )}
        </section>
      )}
      <section>
        <div className="panelhead">
          <h2>{tr("Event timeline", "Хронологія подій")}</h2>
          <small>
            {filtered.length} {tr("events", "подій")}
          </small>
        </div>
        {visible.map((e, i) => (
          <React.Fragment key={e.id}>
            {(i === 0 ||
              day.format(e.time) !== day.format(visible[i - 1].time)) && (
              <h3 className="audit-day">{day.format(e.time)}</h3>
            )}
            <a
              key={e.id}
              className="entry auditrow"
              href={"#audit/" + (e.task?.id || "_") + "/" + e.id}
            >
              <i />
              <span className="grow">
                <small>
                  {e.task?.id || tr("Workspace", "Простір")}
                  {e.node
                    ? " · " +
                      t(
                        e.task?.graph?.find((n) => n.id === e.node)?.name ||
                          e.node,
                      )
                    : ""}{" "}
                  {e.attempt ? " / " + e.attempt : ""}
                </small>
                <b>{t(e.label)}</b>
                <small>{e.artifact || t(e.actor)}</small>
              </span>
              <small>{clock.format(e.time)}</small>
              <ChevronRight size={14} />
            </a>
          </React.Fragment>
        ))}
        {!filtered.length && (
          <p className="empty">
            {tr("No matching events", "Подій не знайдено")}
          </p>
        )}
        {visible.length < filtered.length && (
          <div className="panelhead">
            <button className="btn" onClick={() => setLimit(limit + 40)}>
              {tr("Show older events", "Показати давніші події")}
            </button>
          </div>
        )}
      </section>
    </>
  );
}
export function Account({ account, logout, updateLang, prefs, setPrefs }) {
  return (
    <>
      <div className="gridcards">
        <section>
          <ShieldCheck />
          <small>{tr("SIGNED IN AS", "ОБЛІКОВИЙ ЗАПИС")}</small>
          <h2>{account.name}</h2>
          <p>
            {account.email ||
              tr("Local demonstration account", "Локальний демоакаунт")}
          </p>
          <dl>
            <dt>{tr("Role", "Роль")}</dt>
            <dd>
              {account.role === "admin"
                ? tr("Administrator", "Адміністратор")
                : tr("Reader", "Спостерігач")}
            </dd>
            <dt>{tr("Identity provider", "Провайдер входу")}</dt>
            <dd>{account.provider}</dd>
          </dl>
          <button className="btn" onClick={logout}>
            {t("Вийти")}
          </button>
        </section>
        <section>
          <Layers3 />
          <h2>{tr("Personal preferences", "Особисті налаштування")}</h2>
          <p>
            {tr(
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
        <table>
          <thead>
            <tr>
              <th>{tr("Capability", "Можливість")}</th>
              <th>Admin</th>
              <th>Reader</th>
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
