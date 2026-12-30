// The registered release targets of a project: members read them, the owner adds and edits them.
import React, { useState } from "react";
import { tr } from "../i18n.js";

/** name, label, hint, example */
const FIELDS = [
  ["target_id", ["Target name", "Назва цілі"], ["Lowercase letters, digits and hyphens. CI reports releases under this name.", "Малі латинські літери, цифри та дефіси. Під цією назвою CI звітує про релізи."], "shop-staging"],
  ["namespace", ["Namespace", "Простір імен"], ["Kubernetes namespace of the workload.", "Простір імен Kubernetes, де працює навантаження."], "apps-staging"],
  ["deployment", ["Deployment", "Deployment"], ["Name of the Kubernetes Deployment.", "Назва Kubernetes Deployment."], "shop"],
  ["image_repo", ["Image repository", "Репозиторій образів"], ["Where the released image is published, without a tag.", "Куди публікується образ релізу, без тегу."], "ghcr.io/owner/shop"],
  ["public_host", ["Public host", "Публічний хост"], ["Host name the release serves.", "Імʼя хоста, який обслуговує реліз."], "shop.example.com"],
  ["source_repository", ["Source repository", "Репозиторій коду"], ["owner/name of the repository whose build evidence is trusted.", "owner/name репозиторію, доказам збірки з якого довіряють."], "owner/shop"],
  ["source_workflow", ["Build workflow", "Workflow збірки"], ["The workflow reference that may report evidence.", "Посилання на workflow, якому дозволено надсилати докази."], "owner/shop/.github/workflows/build.yml@refs/heads/main"],
  ["deploy_repository", ["Deploy repository", "Репозиторій розгортання"], ["owner/name of the repository that deploys.", "owner/name репозиторію, який розгортає."], "owner/infrastructure"],
  ["deploy_workflow", ["Deploy workflow", "Workflow розгортання"], ["Path of the deploy workflow in that repository.", "Шлях до workflow розгортання в цьому репозиторії."], ".github/workflows/deploy.yml"],
];

export function ReleaseTargets({ projectId, targets, actions, admin }) {
  // A target name being edited, or null for a new one.
  const [editing, edit] = useState(null);
  const current = targets.find((target) => target.target_id === editing);
  return (
    <section className="pad deployment-settings" aria-labelledby="release-targets">
      <h2 id="release-targets">{tr("Release targets", "Цілі релізів")}</h2>
      <p>
        {tr(
          "A target says where a release goes and which workflows are trusted for it. Registering a target grants no deploy credential. The staging → production order and the production approval cannot be changed here.",
          "Ціль визначає, куди йде реліз і яким workflow для неї довіряють. Реєстрація цілі не дає жодних облікових даних для розгортання. Порядок staging → production і погодження production тут змінити не можна.",
        )}
      </p>
      {targets.length ? (
        <ul className="target-list">
          {targets.map((target) => (
            <li className="row" key={target.target_id}>
              <span className="grow">
                <b>{target.target_id}</b>
                <small>
                  {target.namespace}/{target.deployment} · {target.public_host}
                </small>
                <small>{target.image_repo}</small>
              </span>
              {admin && (
                <button
                  type="button"
                  className="btn"
                  aria-label={tr("Edit ", "Редагувати ") + target.target_id}
                  onClick={() => edit(target.target_id)}
                >
                  {tr("Edit", "Редагувати")}
                </button>
              )}
            </li>
          ))}
        </ul>
      ) : (
        <p className="empty">{tr("No target is registered yet.", "Ще не зареєстровано жодної цілі.")}</p>
      )}
      {admin && (
        <TargetForm
          key={editing ?? ""}
          target={current}
          save={(target) => actions.saveTarget(projectId, target)}
          done={() => edit(null)}
        />
      )}
    </section>
  );
}

function TargetForm({ target, save, done }) {
  const blank = () =>
    Object.fromEntries([...FIELDS.map(([name]) => [name, target?.[name] ?? ""]), ["base_digest", ""]]);
  const [values, set] = useState(blank),
    [error, fail] = useState(null),
    [saving, setSaving] = useState(false);
  const field = (name, label, hint, props) => (
    <div key={name}>
      <label>
        {label}
        <input
          value={values[name]}
          onChange={(e) => set({ ...values, [name]: e.target.value })}
          aria-describedby={"target-" + name}
          maxLength={200}
          {...props}
        />
      </label>
      <small id={"target-" + name}>{hint}</small>
    </div>
  );
  return (
    <form
      onSubmit={async (event) => {
        event.preventDefault();
        if (saving) return;
        setSaving(true);
        fail(null);
        const body = Object.fromEntries(Object.entries(values).map(([name, value]) => [name, value.trim()]));
        body.base_digest ||= null;
        try {
          await save(body);
          if (target) done();
          else set(blank());
        } catch (err) {
          fail(err);
        }
        setSaving(false);
      }}
    >
      <h3>{target ? tr("Edit ", "Редагування ") + target.target_id : tr("New target", "Нова ціль")}</h3>
      <div className="fields">
        {FIELDS.map(([name, label, hint, example]) =>
          field(name, tr(...label), tr(...hint), {
            required: true,
            placeholder: example,
            readOnly: name === "target_id" && !!target,
          }),
        )}
        {!target &&
          field(
            "base_digest",
            tr("Current image digest (optional)", "Поточний digest образу (необовʼязково)"),
            tr(
              "The image that runs there now. It is set once; releases move it afterwards.",
              "Образ, який працює там зараз. Задається один раз, далі його змінюють релізи.",
            ),
            { placeholder: "sha256:…" },
          )}
      </div>
      {error && (
        <p role="alert" className="error">
          {tr(error.message, error.uk ?? error.message)}
        </p>
      )}
      <div className="dialogfoot">
        {target && (
          <button type="button" className="btn" onClick={done}>
            {tr("Cancel", "Скасувати")}
          </button>
        )}
        <button className="btn primary" aria-disabled={saving}>
          {target ? tr("Save changes", "Зберегти зміни") : tr("Register target", "Зареєструвати ціль")}
        </button>
      </div>
    </form>
  );
}
