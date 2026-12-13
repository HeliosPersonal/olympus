# Clarifications

| Topic | Clarified constraint | Source or decision status |
|---|---|---|
| Stable identity | Environment, display label, effective protection, binding revision, cluster namespace and Infisical path are distinct. | PR-03 and F02. |
| Read-only probe | Verification applies only to the scoped operation and expiry. Probe status does not grant capabilities. | PA-10. |
| Secret boundaries | A protected value channel carries authorized create and update inputs. Read values return only to the authorized data-plane consumer. Ordinary UI and model context get metadata and safe references. Delete is version-checked. | AD §8 and PA-10. |
| Production-only | Trusted non-deploy verifier publishes an authentic artifact-bound receipt. A separate exact owner approval still governs claim and deploy. | PA-04 and production SAD. |

## Remaining gates
- **Platform owner.** Verify canonical Kubernetes binding, personal Azure identity and F04–F06 transition evidence before enabling changed live targets.
- **Secrets owner.** Verify provider CAS or equivalent reconciliation support and approve a disposable isolated test identity and path before live writes. Keep unsupported preconditions blocked.
- **Release owner.** Verify an independent evidence producer, accepted profile, artifact binding and executable fallback before enabling live production-only. Run negative tests through all capable entry points.
