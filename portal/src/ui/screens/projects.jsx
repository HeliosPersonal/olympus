import React from "react";
import { ArrowRight, Folder, GitBranch } from "lucide-react";
import { t as tx, tr } from "../i18n.js";
import { B } from "../common.jsx";

export function Projects({ source, data, switchP }) {
  return (
    <>
      {!source.can("createProject") && (
        <p className="intro">
          {tr("Projects cannot be added in this portal yet.", "Додавати проєкти в порталі поки не можна.")}
        </p>
      )}
      <div className="gridcards project-catalog">
        {data.projects.map((x) => (
          <section key={x.id}>
            <Folder />
            <h2>{tx(x.name)}</h2>
            {x.description && <p>{x.description}</p>}
            {x.repository && (
              <div className="repo-line">
                <GitBranch size={14} />
                <code>{x.repository}</code>
              </div>
            )}
            {x.delivery && <p>{x.delivery}</p>}
            {x.resources?.length > 0 && (
              <div className="project-footprint">
                <h3>
                  {x.repository && !x.targets
                    ? tr("Repository paths", "Файли та каталоги")
                    : tr("Provisioned resources", "Створені ресурси")}
                </h3>
                {x.resources.map((r) => (
                  <code key={r}>{r}</code>
                ))}
              </div>
            )}
            <p className="catalog-count">
              {data.tasks.filter((t) => t.project === x.id).length}{" "}
              {x.version
                ? tx("задач · Workflow v")
                : data.tasks.filter((t) => t.project === x.id).length === 1
                  ? tr("task", "задача")
                  : tr("tasks", "задач")}
              {x.version || null}
            </p>
            <B onClick={() => switchP(x.id)}>
              {" "}
              {tx("Відкрити проєкт")} <ArrowRight size={14} />
            </B>
          </section>
        ))}
      </div>
    </>
  );
}
