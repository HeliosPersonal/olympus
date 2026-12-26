# Pre-implementation gate

The [architecture decisions](architecture-decisions.md) and [current implementation queue](implementation-plan.md) supersede earlier Node, SQLite, direct Google and Constant Learning staging assumptions. Earlier cards and test records are available in Git history. Review current acceptance and verification for each active card.

## Before dispatch

| Scope | Gate |
|---|---|
| Active task | Confirm its predecessors, task scope, acceptance and applicable design contracts. Verify the pinned checkout and required authorization, then run one card at a time. |
| Next task | Take it from `node tools/sdd/task-route.js next`. The [project status](status.md) lists the open cards. |
| Backend work | Use only the Rust/PostgreSQL dossiers in the active queue. Staged SQLite examples from earlier dossiers are historical and do not enter the runtime migration path. Confirm data and API decisions at the relevant card gate. |
| Live platform work | Prove provider access, scopes, approved change set and rollback. OpenObserve staging-signal checks do not create an app staging target. |
| Constant Learning live production | Pass the complete synthetic workflow, verify activated protected delivery and effective denial of old paths, prove production target scope and obtain explicit owner approval for the verified image. Live rollback requires its own approval. |
| Product expansion | Planning-only until scoped decisions, test plan and independent review support release into the implementation queue. ARCH-16–33 and ARCH-25a are decided. See the [decision record](architecture-decisions.md#accepted-on-2026-12-13). |
| Formal SDD signoff | The new cards have a task and acceptance trace. Review the applicable design and contract gates before implementation. This gate does not attest that all formal SDD stages have passed. |
