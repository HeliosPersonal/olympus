# Clarifications

| Topic | Clarified constraint | Source or decision status |
|---|---|---|
| Graph and layout | Socket edges define dependencies. Coordinates remain presentation data and snapshot with the published revision. Rework is a bounded attempt, not a literal back-edge. | PR-05 and durable execution. |
| Parallel joins | All required inputs need their configured typed result. Optional inputs are explicit. Parent failure keeps dependent nodes ineligible. | Proposed implementation of PA-08. |
| Model scope | A model and its cost can change independently of the role grant. Default replacement policy is off, and an enabled policy pins ordered equivalents. | PR-10 and AD §8. |
| Production policy | Resolve protection from W04, not from an environment name. Every branch into a protected destination must meet the applicable policy. | PA-04 and production SAD. |

## Remaining gates
- **Execution lead.** Verify graph limits and equivalent-model calibration before enabling product defaults. Use explicit bounded fixture catalogues in the meantime.
- **Release owner and W04 maintainer.** Supply a verified substitute policy before live production-only dispatch. Publication can retain a release-blocked diagnostic.
- **Identity and task workspace leads.** Verify role and project membership changes and run lookup compatibility before connecting editor writes to production UI.
