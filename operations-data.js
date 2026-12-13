// Service identities and namespace boundaries follow the three local repositories.
// Readiness, log excerpts and credential references illustrate a simulated cluster.
export const integrationDefaults = {
  Kubernetes: {
    endpoint: "https://kubernetes.default.svc",
    ref: "ref://helios/cluster/inspector-service-account",
    active: true,
  },
  Infisical: {
    endpoint: "https://eu.infisical.com",
    ref: "ref://helios/infisical/machine-identity",
    active: true,
  },
  GitHub: {
    endpoint: "https://github.com/HeliosPersonal",
    ref: "ref://helios/github/app-installation",
    active: true,
  },
  OpenTelemetry: {
    endpoint: "http://grafana-alloy.monitoring.svc.cluster.local:4318",
    ref: "ref://helios/monitoring/grafana-cloud-exporter",
    active: true,
  },
};
const projectId = (project) =>
  typeof project === "string" ? project : project.id;
export function environmentsFor(project) {
  if (typeof project === "object" && Object.keys(project.targets || {}).length) {
    return Object.keys(project.targets);
  }
  return projectId(project) === "helios"
    ? ["production"]
    : ["staging", "production"];
}
function resource(name, namespace, kind, status, log, ref) {
  return { name, namespace, kind, status, log, ref };
}
export function resourcesFor(project, env) {
  const id = projectId(project);
  if (!environmentsFor(project).includes(env) || !["staging", "production"].includes(env)) return [];
  if (id === "helios") {
    if (env !== "production") return [];
    return [
      resource(
        "postgres",
        "infra-production",
        "StatefulSet",
        "1/1 ready · persistent storage bound",
        "LOG: checkpoint complete; buffers written in 1.8 s",
        "ref://helios/terraform/postgres",
      ),
      resource(
        "rabbitmq",
        "infra-production",
        "StatefulSet",
        "1/1 ready · AMQP listener 5672",
        "AMQP listener accepting connections on port 5672",
        "ref://helios/terraform/rabbitmq",
      ),
      resource(
        "cloudflared",
        "ingress",
        "Deployment",
        "Tunnel connected · metrics endpoint ready",
        "Registered tunnel connection using QUIC transport",
        "ref://helios/ingress/cloudflared-tunnel-token",
      ),
      resource(
        "grafana-alloy",
        "monitoring",
        "Collector",
        "OTLP receiver ready · gRPC 4317 / HTTP 4318",
        "Exporter queue drained after remote-write retry",
        "ref://helios/monitoring/grafana-cloud-exporter",
      ),
      resource(
        "node-exporter",
        "monitoring",
        "DaemonSet",
        "1/1 nodes reporting · K3s",
        "Filesystem collector completed; mount statistics available",
        "ref://helios/monitoring/scrape-identity",
      ),
    ];
  }
  const ns = project.targets?.[env] ||
    (id === "learning" || id === "overflow" ? "apps-" + env : id + "-" + env);
  const repository = id === "learning" ? "constant-learning" : id;
  const ref = "ref://infisical/" + repository + "/" + env;
  if (id === "learning")
    return [
      resource(
        "constant-learning",
        ns,
        "Deployment",
        "1/1 ready · Recreate · HTTP 8888",
        env === "production"
          ? "ReminderPlannerJob finished; next reminder window scheduled"
          : "GET /api/telegram/health completed 200",
        ref + "/app",
      ),
    ];
  if (id === "overflow") {
    const services = [
      ["chat-svc", 1, "Chat stream completed; token usage recorded"],
      [
        "estimation-svc",
        2,
        "Planning Poker round persisted; room update published",
      ],
      [
        "profile-svc",
        2,
        "Profile query completed; PostgreSQL connection returned",
      ],
      ["stats-svc", 1, "Marten projection advanced to latest committed event"],
      ["notification-svc", 1, "Notification acknowledged after email handoff"],
      ["overflow-webapp", 3, "GET / completed; Next.js response sent"],
      ["searxng", 1, "Search request completed; upstream results merged"],
    ];
    return services.map(([name, replicas, log]) => {
      const n = env === "production" ? replicas : 1;
      return resource(
        name,
        ns,
        "Deployment",
        n + "/" + n + " ready · rollout available",
        log,
        ref + "/" + name,
      );
    });
  }
  return [];
}
