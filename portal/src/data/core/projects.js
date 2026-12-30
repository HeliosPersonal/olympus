import { apiPost } from "../../api/client.ts";

const project = ({ id, slug, name, repository = null }) => ({
  id,
  slug,
  name,
  description: "",
  repository,
  resources: [],
  targets: {},
  graph: [],
  profiles: {},
  version: 0,
  incidents: [],
});

// The client keeps no field list, so a refusal is explained by its status and code.
// Both languages travel with the error: the dialog picks one.
const refusal = (err) => {
  if (err.code === "project_exists") {
    return ["A project with this slug already exists.", "Проєкт із такою короткою назвою вже є."];
  }
  if (err.status === 422) return ["The core refused the name or slug.", "Ядро відхилило назву або коротку назву."];
  return ["Could not add the project: " + err.message, "Не вдалося додати проєкт: " + err.message];
};

export default {
  pages: ["projects"],
  unavailable: null,
  can: ["createProject"],
  async load(ctx, data) {
    ctx.raw.projects = await ctx.client.listProjects();
    data.projects = ctx.raw.projects.map(project);
  },
  actions(ctx) {
    return {
      async createProject({ slug, name }) {
        let created;
        try {
          created = await apiPost(ctx.client, "/api/v1/projects", { slug, name });
        } catch (err) {
          const [en, uk] = refusal(err);
          throw Object.assign(new Error(en, { cause: err }), { uk });
        }
        // The shell can select the project only once its data holds it.
        await ctx.reload();
        return created.project.id;
      },
    };
  },
};
