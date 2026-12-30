// The New project dialog.
import React, { useState } from "react";
import { t, tr } from "../i18n.js";
import { integrations } from "../panels.jsx";
import { environmentsFor, resourcesFor } from "../../operations/operations-data.js";
const slugOf = (name) =>
  name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");

export function Provision(props) {
  return props.source.kind === "core" ? <AddProject {...props} /> : <ProvisionDemo {...props} />;
}

// The core registers a name and a slug; nothing else is provisioned yet.
function AddProject({ create, close }) {
  const [name, N] = useState(""),
    [typed, S] = useState(null),
    [error, E] = useState(""),
    [sending, Sending] = useState(false);
  const slug = typed ?? slugOf(name).slice(0, 63);
  return (
    <div className="overlay">
      <form
        className="dialog provision-dialog"
        onSubmit={async (e) => {
          e.preventDefault();
          if (sending) return;
          if (!name.trim()) return E(tr("Enter a project name.", "Введи назву проєкту."));
          Sending(true);
          E("");
          try {
            await create({ slug, name: name.trim() });
          } catch (err) {
            E(tr(err.message, err.uk ?? err.message));
          } finally {
            Sending(false);
          }
        }}
      >
        <Header close={close} />
        <label>
          {tr("Name", "Назва")}
          <input required autoFocus maxLength={200} value={name} onChange={(e) => N(e.target.value)} />
        </label>
        <label>
          {tr("Slug", "Коротка назва (slug)")}
          <input
            required
            maxLength={63}
            pattern="[a-z0-9][a-z0-9\-]*"
            title={tr(
              "Lowercase letters, digits and hyphens, not starting with a hyphen",
              "Малі латинські літери, цифри та дефіси; не починається з дефіса",
            )}
            value={slug}
            onChange={(e) => S(e.target.value)}
          />
        </label>
        <p>
          {tr(
            "Repository, secrets and namespaces are not provisioned from the portal yet.",
            "Репозиторій, секрети та простори імен поки не створюються з порталу.",
          )}
        </p>
        {error && <p className="error" role="alert">{error}</p>}
        <button className="btn primary" aria-disabled={sending || undefined}>
          {tr("Add project", "Додати проєкт")}
        </button>
      </form>
    </div>
  );
}

function Header({ close }) {
  return (
    <div className="panelhead">
      <h2>{t("Новий проєкт")}</h2>
      <button type="button" className="btn" aria-label={tr("Close", "Закрити")} onClick={close}>
        ×
      </button>
    </div>
  );
}

function ProvisionDemo({ create, close, db, busy }) {
  const [name, N] = useState(""),
    [slug, S] = useState(""),
    [desc, D] = useState(""),
    [error, E] = useState(""),
    [includeStaging, setIncludeStaging] = useState(true);
  const repo = slug || slugOf(name);
  const targets = {
    ...(includeStaging ? { staging: repo + "-staging" } : {}),
    production: repo + "-production",
  };
  return (
    <div className="overlay">
      <form
        className="dialog provision-dialog"
        onSubmit={async (e) => {
          e.preventDefault();
          if (
            !repo ||
            db.projects.some(
              (x) =>
                x.id === repo ||
                x.name.toLowerCase() === name.trim().toLowerCase(),
            )
          )
            return E(
              tr(
                "Choose a unique project and repository name.",
                "Обери унікальну назву проєкту й репозиторію.",
              ),
            );
          const occupied = new Set(
            db.projects.flatMap((pr) =>
              environmentsFor(pr).flatMap((env) => [
                ...resourcesFor(pr, env).map((r) => r.namespace),
                pr.targets?.[env],
                ...(pr.resources || []).filter((r) => r === pr.id + "-" + env),
              ]),
            ),
          );
          if (Object.values(targets).some((ns) => occupied.has(ns)))
            return E(
              tr(
                "A target namespace is already in use. Choose another repository slug.",
                "Цільовий простір імен уже використовується. Обери іншу назву репозиторію.",
              ),
            );
          await create({
            id: repo,
            repository: repo,
            targets,
            name: name.trim(),
            description: desc,
            resources: [
              "github/" + repo,
              "infisical/" + repo,
              ...Object.values(targets),
            ],
          });
        }}
      >
        <Header close={close} />
        <label>
          {t("Назва")}
          <input
            required
            autoFocus
            value={name}
            onChange={(e) => N(e.target.value)}
          />
        </label>
        <label>
          {tr("Repository slug", "Назва репозиторію")}
          <input
            required
            maxLength={52}
            pattern="(?=.{1,52}$)[a-z0-9]+(-[a-z0-9]+)*"
            value={repo}
            onChange={(e) => S(e.target.value)}
          />
        </label>
        <label>
          {tr("Project goal", "Ціль проєкту")}
          <textarea required value={desc} onChange={(e) => D(e.target.value)} />
        </label>
        <label>
          {tr("Deployment environments", "Середовища розгортання")}
          <select value={includeStaging ? "both" : "production"} onChange={(e) => setIncludeStaging(e.target.value === "both")}>
            <option value="both">{tr("Staging and production", "Staging і production")}</option>
            <option value="production">{tr("Production only", "Лише production")}</option>
          </select>
        </label>
        <div className="provision-preview">
          <h3>{tr("Provisioning preview", "План створення")} · demo</h3>
          <pre>
            {[
              "GitHub → " + repo,
              "Infisical → /" + repo,
              tr("Dedicated namespaces", "Виділені простори імен") +
                " → " +
                Object.values(targets).join(", "),
              tr(
                "Workflow → standard application",
                "Workflow → стандартний застосунок",
              ),
            ].join("\n")}
          </pre>
        </div>
        {error && <p className="error" role="alert">{error}</p>}
        <button
          disabled={integrations
            .slice(0, 3)
            .some((s) => db.connections?.[s]?.active === false)}
          className="btn primary"
          aria-disabled={busy || undefined}
        >
          {tr("Provision demo project", "Створити демопроєкт")}
        </button>
        {integrations
          .slice(0, 3)
          .some((s) => db.connections?.[s]?.active === false) && (
          <p>
            {tr(
              "Enable required cluster integrations first.",
              "Спочатку увімкни необхідні інтеграції.",
            )}
          </p>
        )}
      </form>
    </div>
  );
}
