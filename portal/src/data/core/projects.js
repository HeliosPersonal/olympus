const project = ({ id, slug, name }) => ({
  id,
  slug,
  name,
  description: "",
  repository: null,
  resources: [],
  targets: {},
  graph: [],
  profiles: {},
  version: 0,
  incidents: [],
});

export default {
  pages: ["projects"],
  unavailable: null,
  can: [],
  async load(ctx, data) {
    ctx.raw.projects = await ctx.client.listProjects();
    data.projects = ctx.raw.projects.map(project);
  },
  actions() {
    return {};
  },
};
