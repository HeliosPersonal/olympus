// The titles the portal shows for the keys of the default workflow (src/ui/names.ts).
const NAMES = {
  context: "Context",
  analysis: "Analysis",
  developer: "Development",
  qa: "Tests",
  join_dev_qa: "Join",
  paired_verify: "Paired check",
  oracle_review: "Oracle review",
  oracle_gate: "Oracle gate",
  gate_implementation: "Code gate",
  gate_tests: "Test gate",
  ci: "CI",
  ci_gate: "CI gate",
  merge: "Merge",
  candidate: "Candidate build",
  approval: "Approval",
  deploy: "Deploy",
};
export const stepName = (key) => NAMES[key] ?? key;
