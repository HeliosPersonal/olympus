// Display presets for the simulator. Custom model and adapter IDs pass through
// the same execution contract, including when a run resumes from a checkpoint.
export const runners = {
  codex: { name: "Codex", models: ["gpt-5-codex"] },
  claude: { name: "Claude Code", models: ["Sonnet", "Haiku", "Opus"] },
  local: { name: "Local runtime", models: ["Local"] },
  custom: { name: "Custom adapter", models: [] },
};
export const operationalProfiles = {
  triage: { name: "Incident analyst", runner: "claude", model: "Sonnet" },
  assistant: {
    name: "Cluster assistant",
    runner: "codex",
    model: "gpt-5-codex",
  },
};
export function execution(profile, node = {}) {
  const model = node.model || profile.model;
  const fixed =
    !profile.runner && { CI: "ci", Вручну: "manual" }[profile.model];
  if (fixed) return { runner: fixed, model: profile.model, adapter: fixed };
  // Legacy block overrides predate runner IDs and use model family aliases.
  const legacy =
    node.model &&
    !node.runner &&
    ["Local", "Sonnet", "Haiku", "Opus"].includes(node.model);
  const runner =
    node.runner ||
    (legacy ? (node.model === "Local" ? "local" : "claude") : profile.runner) ||
    (model === "Local" ? "local" : "claude");
  return {
    runner,
    model,
    adapter: runner === "custom" ? node.adapter || profile.adapter : runner,
  };
}
export function displayRunner({ runner, adapter }) {
  return runner === "custom"
    ? adapter
    : runners[runner]?.name || runner.toUpperCase();
}
export function simulateInvocation(profile, node) {
  const binding = execution(profile, node);
  const tokens = ["ci", "manual"].includes(binding.runner)
    ? 0
    : 900 + node.id.length * 175;
  return {
    ...binding,
    tokens,
    cost: tokens * (binding.model === "Haiku" ? 0.000003 : 0.000012),
  };
}
