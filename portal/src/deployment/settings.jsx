import React, { useState } from "react";
import { ArrowDown, ArrowUp, Plus, X } from "lucide-react";
import { configureDeployment, deploymentStep, environmentName } from "./targets.js";
import { environmentsFor, resourcesFor } from "../operations/operations-data.js";
import { validate } from "../workflow/engine.js";
import { tr } from "../ui/i18n.js";

export function DeploymentSettings({ p, admin, change, busy }) {
  const [targets, setTargets] = useState(() => Object.fromEntries(
    environmentsFor(p).map((env) => [
      env,
      p.targets?.[env] || resourcesFor(p, env)[0]?.namespace || p.id + "-" + env,
    ]),
  ));
  const [order, setOrder] = useState(() => p.deploymentOrder ||
    environmentsFor(p).filter((env) => p.graph.some((n) => n.id === deploymentStep(p.graph, env))));
  const [slug, setSlug] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  function addTarget() {
    const name = slug.trim().toLowerCase();
    if (!/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(name) || Object.hasOwn(targets, name)) {
      setError(tr("Enter a unique environment slug.", "Вкажи унікальну назву середовища."));
      return;
    }
    setTargets({ ...targets, [name]: (p.id + "-" + name).slice(0, 63).replace(/-+$/, "") });
    setSlug("");
    setError("");
  }

  function move(env, offset) {
    const current = order.indexOf(env);
    const next = [...order];
    [next[current], next[current + offset]] = [next[current + offset], next[current]];
    setOrder(next);
  }

  async function save(e) {
    e.preventDefault();
    setError("");
    setSaving(true);
    try {
      // The update derives the release chain from the latest published graph.
      const saved = await change((_, project) => {
        const graph = configureDeployment(project, targets, order);
        validate(graph);
        project.targets = targets;
        project.deploymentOrder = order;
        project.graph = graph;
        project.version++;
      }, "Deployment settings published");
      if (!saved) setError(tr("Could not save deployment settings.", "Не вдалося зберегти налаштування."));
    } finally {
      setSaving(false);
    }
  }

  return (
    <section className="pad deployment-settings">
      <h2>{tr("Project deployment settings", "Налаштування розгортань проєкту")}</h2>
      <p>{tr("Configure available targets and the order used by new runs. Production always requires approval.", "Налаштуй доступні цілі та порядок для нових запусків. Production завжди потребує погодження.")}</p>
      <form onSubmit={save}>
        <fieldset disabled={!admin || saving}>
          {Object.entries(targets).map(([env, ns]) => (
            <div className="deployment-target-row" key={env}>
              <b>{environmentName(env)}</b>
              <label>
                {tr("Namespace", "Простір імен")}
                <input required value={ns} onChange={(e) => setTargets({ ...targets, [env]: e.target.value })}/>
              </label>
              <label className="check">
                <input type="checkbox" checked={order.includes(env)} onChange={(e) => setOrder(
                  e.target.checked ? [...order, env] : order.filter((item) => item !== env))}/>
                {tr("Use in pipeline", "Використовувати в пайплайні")}
              </label>
              <button type="button" className="btn" aria-label={tr("Remove ", "Вилучити ") + environmentName(env)} onClick={() => {
                setTargets(Object.fromEntries(Object.entries(targets).filter(([item]) => item !== env)));
                setOrder(order.filter((item) => item !== env));
              }}><X size={14}/></button>
            </div>
          ))}
          <div className="actions deployment-add">
            <label>
              {tr("New environment slug", "Назва нового середовища")}
              <input value={slug} onChange={(e) => setSlug(e.target.value)} />
            </label>
            <button type="button" className="btn" onClick={addTarget}><Plus size={14}/>{tr("Add environment", "Додати середовище")}</button>
          </div>
          <h3>{tr("Deployment order", "Порядок розгортання")}</h3>
          <ol className="deployment-order">
            {order.map((env, index) => (
              <li key={env}>
                <span>{index + 1}. {environmentName(env)}</span>
                <div className="actions">
                  <button type="button" className="btn" disabled={index === 0} onClick={() => move(env, -1)} aria-label={tr("Move up: ", "Перемістити вище: ") + environmentName(env)}><ArrowUp size={14}/></button>
                  <button type="button" className="btn" disabled={index === order.length - 1} onClick={() => move(env, 1)} aria-label={tr("Move down: ", "Перемістити нижче: ") + environmentName(env)}><ArrowDown size={14}/></button>
                </div>
              </li>
            ))}
          </ol>
          {admin && <button className="btn primary" disabled={!order.length} aria-disabled={busy}>{tr("Save deployment settings", "Зберегти налаштування розгортання")}</button>}
        </fieldset>
        {error && <p role="alert">{error}</p>}
      </form>
    </section>
  );
}
