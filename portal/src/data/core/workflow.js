// The published workflow of the selected project, shaped for the demo canvas and back.
import { apiGet, apiPost } from "../../api/client.ts";

const enc = encodeURIComponent;
const path = (projectId) => `/api/v1/projects/${enc(projectId)}/workflow`;

/** The palette of the canvas and the roles of the core. */
const PALETTE_ROLE = { dev: "developer", qa: "qa", oracle: "oracle" };
export const paletteId = (role) => (role === "developer" ? "dev" : role);

/** A node of the canvas keeps what it does not edit in `core`, rework edges with their source. */
export function toDemo(graph) {
  return graph.nodes.map((node) => ({
    id: node.key,
    agent: node.kind === "agent" ? paletteId(node.role) : node.kind,
    name: node.title,
    deps: graph.edges.filter((e) => e.kind === "next" && e.to === node.key).map((e) => e.from),
    core: {
      schema: graph.schema_version,
      kind: node.kind,
      role: node.role,
      config: node.config,
      rework: graph.edges
        .filter((e) => e.kind === "rework" && e.from === node.key)
        .map(({ to, max_iterations }) => ({ to, max_iterations })),
    },
  }));
}

export function toCore(draft) {
  const keys = new Set(draft.map((n) => n.id));
  return {
    schema_version: draft[0]?.core.schema ?? 1,
    nodes: draft.map((n) => ({
      key: n.id,
      kind: n.core.kind,
      title: n.name,
      role: n.core.role,
      config: n.core.config,
    })),
    edges: [
      ...draft.flatMap((n) => n.deps.map((from) => ({ from, to: n.id, kind: "next", max_iterations: null }))),
      ...draft.flatMap((n) =>
        n.core.rework
          .filter((edge) => keys.has(edge.to))
          .map((edge) => ({ from: n.id, to: edge.to, kind: "rework", max_iterations: edge.max_iterations })),
      ),
    ],
  };
}

/** A new agent block of the palette. Its key is free in `draft`. */
export function addBlock(draft, palette, name, deps) {
  const role = PALETTE_ROLE[palette];
  const taken = new Set(draft.map((n) => n.id));
  let id = role;
  for (let i = 2; taken.has(id); i++) id = `${role}_${i}`;
  return {
    id,
    agent: palette,
    name,
    deps,
    core: { schema: draft[0]?.core.schema ?? 1, kind: "agent", role, config: {}, rework: [] },
  };
}

/** What the canvas cannot draw. Everything else is judged by the core on publish. */
export function blockProblem(draft) {
  if (draft.some((n) => !n.name.trim())) return "Кожному блоку потрібна назва.";
  const known = new Set();
  const pending = [...draft];
  while (pending.length) {
    const i = pending.findIndex((n) => n.deps.every((d) => known.has(d)));
    if (i < 0) return "Граф містить цикл або невідому залежність.";
    known.add(pending.splice(i, 1)[0].id);
  }
  return null;
}

const CONFLICT = "Опубліковано іншу ревізію workflow. Відкрийте опубліковану версію і повторіть зміну.";
// `actions()` runs on every render, so a publish in flight is kept per client.
const publishing = new WeakSet();

export default {
  pages: ["builder"],
  unavailable: null,
  can: ["publishWorkflow"],
  async load(ctx, data) {
    const project = data.projects.find((p) => p.id === ctx.view.projectId);
    if (!project) return;
    try {
      const published = await apiGet(ctx.client, path(project.id));
      project.graph = toDemo(published.graph);
      project.version = published.revision;
    } catch (err) {
      if (err.code !== "workflow_not_found") throw err;
      project.workflowMissing = true;
    }
  },
  actions(ctx) {
    const { client } = ctx;
    return {
      /** The new revision number, or false with the reason shown. */
      async publishWorkflow(projectId, draft, baseRevision) {
        if (publishing.has(client)) return false;
        publishing.add(client);
        ctx.fail("");
        try {
          const body = { expected_revision: baseRevision, graph: toCore(draft) };
          return (await apiPost(client, path(projectId), body)).revision;
        } catch (err) {
          ctx.fail(err.code === "revision_conflict" ? CONFLICT : err.message);
          return false;
        } finally {
          await ctx.reload();
          publishing.delete(client);
        }
      },
    };
  },
};
