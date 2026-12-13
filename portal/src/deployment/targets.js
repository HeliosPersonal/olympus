export const environmentName = (id) =>
  id === "production" ? "Production" : id === "staging" ? "Staging" : id;

export function deploymentStep(graph, env) {
  const exact = graph?.find((node) => node.environment === env);
  if (exact) return exact.id;
  if (graph?.some((node) => node.environment)) return null;
  return env === "production" ? "prod" : env === "staging" ? "stage" : null;
}

export function configureDeployment(project, targets, order) {
  if (
    !Object.keys(targets).length ||
    !order.length ||
    new Set(order).size !== order.length ||
    order.some((env) => !Object.hasOwn(targets, env))
  ) throw Error("Select at least one configured environment for the pipeline.");
  const validSlug = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
  if (Object.entries(targets).some(([env, ns]) => !validSlug.test(env) || !validSlug.test(ns)))
    throw Error("Use valid environment slugs and Kubernetes namespace names.");

  const former = new Map(project.graph.filter((node) =>
    node.environment || node.id === "prod" ||
    (node.id === "stage" && project.id !== "helios")
  ).map((node) => [node.id, node]));
  function retainedDependencies(deps) {
    return [...new Set(deps.flatMap((id) =>
      former.has(id) ? retainedDependencies(former.get(id).deps) : [id]
    ))];
  }
  const graph = project.graph.filter((node) => !former.has(node.id))
    .map((node) => ({ ...node, deps: retainedDependencies(node.deps) }));
  if (!graph.length) throw Error("The workflow needs at least one step before deployment.");
  const dependedOn = new Set(graph.flatMap((node) => node.deps));
  let deps = graph.filter((node) => !dependedOn.has(node.id)).map((node) => node.id);
  for (const env of order) {
    const id = env === "production" ? "prod" : env === "staging" && !graph.some((node) => node.id === "stage") ? "stage" : "deploy:" + env;
    graph.push({
      id, name: environmentName(env), agent: env === "production" ? "human" : "release",
      environment: env, namespace: targets[env], deps,
    });
    deps = [id];
  }
  return graph;
}
