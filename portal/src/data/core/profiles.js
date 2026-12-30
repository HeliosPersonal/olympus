// The role profiles of the selected project; the builder reads them for the model of each block.
import { apiGet, apiPost } from "../../api/client.ts";

const path = (projectId) => `/api/v1/projects/${encodeURIComponent(projectId)}/profiles`;

const CONFLICT = "Опубліковано іншу ревізію профілю. Відкиньте чернетку і повторіть зміну.";
const MISSING = "Для цієї ролі ще не опубліковано профіль.";
const refusal = (err) =>
  err.code === "revision_conflict" ? CONFLICT : err.code === "profile_missing" ? MISSING : err.message;
// `actions()` runs on every render, so a save in flight is kept per client.
const saving = new WeakSet();

export default {
  pages: ["agents", "builder"],
  unavailable: null,
  can: ["saveProfile"],
  async load(ctx, data) {
    const project = data.projects.find((p) => p.id === ctx.view.projectId);
    if (!project) return;
    try {
      project.roles = (await apiGet(ctx.client, path(project.id))).roles;
    } catch (err) {
      // On the builder the profiles only name models, so their failure is not the screen's.
      if (ctx.view.page === "agents" || err.status === 401) throw err;
    }
  },
  actions(ctx) {
    const { client } = ctx;
    return {
      /** True once the next revision is published; otherwise the reason is shown. */
      async saveProfile(projectId, role, { base, model, effort, instructions }) {
        if (saving.has(client)) return false;
        saving.add(client);
        ctx.fail("");
        try {
          const body = { expected_revision: base, model, effort, instructions };
          await apiPost(client, `${path(projectId)}/${role}`, body);
          return true;
        } catch (err) {
          ctx.fail(refusal(err));
          return false;
        } finally {
          await ctx.reload();
          saving.delete(client);
        }
      },
    };
  },
};
