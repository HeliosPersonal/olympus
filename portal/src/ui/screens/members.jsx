// Members of the workspace, shown to the owner under Access.
import React, { useState } from "react";
import { Plus, UserRound, Users } from "lucide-react";
import { tr } from "../i18n.js";
import { B } from "../common.jsx";
import { Dialog } from "../panels.jsx";

export function Members({ actions, admin, data }) {
  const [dialog, open] = useState(null);
  if (!admin) return null;
  const close = () => open(null);
  const projectNames = (member) => {
    if (member.role === "owner") return tr("All projects", "Усі проєкти");
    if (member.status === "revoked") return tr("No access", "Без доступу");
    const names = member.project_ids.map((id) => data.projects.find((p) => p.id === id)?.name ?? id);
    return names.join(", ") || tr("No projects granted", "Проєкти не надано");
  };
  return (
    <section className="pad" aria-label={tr("Members", "Учасники")}>
      <Users />
      <h2>{tr("Members", "Учасники")}</h2>
      <p>
        {tr(
          "Observers sign in through Keycloak and can only read the projects you grant them.",
          "Спостерігачі входять через Keycloak і можуть лише читати проєкти, які ти їм надав.",
        )}
      </p>
      <B primary onClick={() => open({ kind: "add" })}>
        <Plus size={14} /> {tr("Add observer", "Додати спостерігача")}
      </B>
      <div role="list">
        {data.members.map((member) => (
          <div role="listitem" className="row" key={member.id}>
            <UserRound size={16} aria-hidden="true" />
            <span className="grow">
              <small>
                {member.role === "owner" ? tr("Owner", "Власник") : tr("Observer", "Спостерігач")} ·{" "}
                {member.status === "revoked" ? tr("Revoked", "Відкликано") : tr("Active", "Активний")}
              </small>
              <b>{member.display_name}</b>
              <small>{projectNames(member)}</small>
            </span>
            {member.role !== "owner" && member.status !== "revoked" && (
              <>
                <B onClick={() => open({ kind: "projects", member })}>
                  {tr("Change projects", "Змінити проєкти")}
                </B>
                <B onClick={() => open({ kind: "revoke", member })}>{tr("Revoke", "Відкликати")}</B>
              </>
            )}
          </div>
        ))}
      </div>
      {dialog?.kind === "add" && <AddObserver {...{ actions, close }} projects={data.projects} />}
      {dialog?.kind === "projects" && (
        <ObserverProjects {...{ actions, close }} member={dialog.member} projects={data.projects} />
      )}
      {dialog?.kind === "revoke" && <Revoke {...{ actions, close }} member={dialog.member} />}
    </section>
  );
}

/** A form in a dialog that closes once its write succeeds, and otherwise says why not. */
function WriteDialog({ title, submit, run, close, children }) {
  const [error, fail] = useState(null),
    [saving, setSaving] = useState(false);
  return (
    <Dialog close={close} label={title}>
      <form
        className="dialogbody"
        onSubmit={async (event) => {
          event.preventDefault();
          if (saving) return;
          setSaving(true);
          fail(null);
          try {
            await run();
            close();
          } catch (err) {
            fail(err);
            setSaving(false);
          }
        }}
      >
        {children}
        {error && (
          <p role="alert" className="error">
            {tr(error.message, error.uk ?? error.message)}
          </p>
        )}
        <div className="dialogfoot">
          <button type="button" className="btn" onClick={close}>
            {tr("Cancel", "Скасувати")}
          </button>
          <button className="btn primary" aria-disabled={saving}>
            {submit}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function ProjectChoice({ projects, chosen, choose }) {
  return (
    <fieldset>
      <legend>{tr("Projects the observer can read", "Проєкти, які бачить спостерігач")}</legend>
      {projects.map((project) => (
        <label className="check" key={project.id}>
          <input
            type="checkbox"
            checked={chosen.includes(project.id)}
            onChange={(e) =>
              choose(e.target.checked ? [...chosen, project.id] : chosen.filter((id) => id !== project.id))
            }
          />
          {project.name}
        </label>
      ))}
    </fieldset>
  );
}

function AddObserver({ actions, close, projects }) {
  const [values, set] = useState({ issuer: "", subject: "", display_name: "" }),
    [chosen, choose] = useState([]);
  const title = tr("Add observer", "Додати спостерігача");
  const field = (key, label, hint, props = {}) => (
    <>
      <label>
        {label}
        <input
          required
          value={values[key]}
          onChange={(e) => set({ ...values, [key]: e.target.value })}
          aria-describedby={"observer-" + key}
          {...props}
        />
      </label>
      <small id={"observer-" + key}>{hint}</small>
    </>
  );
  return (
    <WriteDialog
      title={title}
      submit={title}
      close={close}
      run={() => actions.addObserver({ ...values, project_ids: chosen })}
    >
      {field(
        "issuer",
        tr("Identity provider address (issuer)", "Адреса провайдера входу (issuer)"),
        tr(
          "The Keycloak realm address, for example https://keycloak.example.com/realms/name.",
          "Адреса realm у Keycloak, наприклад https://keycloak.example.com/realms/name.",
        ),
        { "data-dialog-focus": true, type: "url" },
      )}
      {field(
        "subject",
        tr("User ID (subject)", "ID користувача (subject)"),
        tr("The ID of the user in the Keycloak admin console.", "ID користувача в консолі Keycloak."),
      )}
      {field(
        "display_name",
        tr("Name", "Ім’я"),
        tr("How the member is shown in Olympus.", "Як учасника буде показано в Olympus."),
        { maxLength: 100 },
      )}
      <ProjectChoice {...{ projects, chosen, choose }} />
    </WriteDialog>
  );
}

function ObserverProjects({ actions, close, member, projects }) {
  const [chosen, choose] = useState(member.project_ids);
  return (
    <WriteDialog
      title={tr("Projects of ", "Проєкти: ") + member.display_name}
      submit={tr("Save", "Зберегти")}
      close={close}
      run={() => actions.setObserverProjects(member.id, chosen)}
    >
      <ProjectChoice {...{ projects, chosen, choose }} />
    </WriteDialog>
  );
}

function Revoke({ actions, close, member }) {
  return (
    <WriteDialog
      title={tr("Revoke ", "Відкликати: ") + member.display_name}
      submit={tr("Revoke access", "Відкликати доступ")}
      close={close}
      run={() => actions.revokeMember(member.id)}
    >
      <p>
        {tr(
          "The member is signed out and loses access at once. The same Keycloak user cannot be added again.",
          "Учасника буде одразу виведено з системи, і він втратить доступ. Того самого користувача Keycloak не можна буде додати знову.",
        )}
      </p>
    </WriteDialog>
  );
}
