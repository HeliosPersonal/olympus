# Runtime flow coverage

These mappings join the numbered acceptance criteria in each spec to the corresponding runtime interaction. The owning package's test plan supplies the verification command and fixture.

| Feature | Flow / branch | Acceptance criteria |
|---|---|---|
| Helios delivery | Read-only readiness → target validation → isolated namespace plan. Missing identity or destructive plan blocks. | AC-01, AC-02, AC-03 |
| Helios delivery | Nonproduction candidate → desired Git revision → scoped apply. Staging producer leaves production idle. | AC-04, AC-05 |
| Helios delivery | Compare observed digest → HTTP readiness → gated isolated staging proof; unknown rollout is visible. | AC-06, AC-07, AC-08 |
| Project onboarding | Preview trusted repository → normalize evidence → validate binding; reject absent or ambiguous provider evidence. | AC-01, AC-02, AC-03 |
| Project onboarding | Lock preview and confirm once; stale/unauthorized input leaves registration intact. | AC-04, AC-05, AC-06 |
| Project onboarding | Owner review and read-only observer paths; rescan re-resolves the chosen branch and preserves record identity. | AC-07, AC-08 |
| Durable execution | Authorized Start resolves canonical branch; repeated key returns original snapshot. | AC-01, AC-08 |
| Durable execution | Claim → checkpoint → reclaim; fence old attempts, reconcile unknown writes and bound rework. | AC-02, AC-06, AC-07 |
| Durable execution | Run both adapters through the shared envelope and isolation checks; refuse malformed output, unavailable runtime or capability. | AC-03, AC-04, AC-05, AC-10 |
| Durable execution | Owner and observer reopen the same persisted projection. | AC-09 |
| Staging evidence | Persist pinned delivery → authorize scope → correlate provider outcome; incomplete and wrong version evidence are blocked. | AC-01, AC-02, AC-03, AC-04 |
| Staging evidence | Check project smoke → observe version-bound window → evaluate completeness; takeover or missing proof cannot become ready. | AC-05, AC-06, AC-07, AC-10 |
| Staging evidence | Expose scoped findings and candidate evidence in task detail. | AC-08, AC-09 |
| Production promotion | Evaluate prerequisites → record one owner decision → expose immutable release candidate. | AC-01, AC-02, AC-03 |
| Production promotion | Authenticate CI claim before write, deny stale or repeated competing claims, prove old CI cannot bypass. | AC-04, AC-05 |
| Production promotion | Observe release, rehearse denial and execute an explicitly authorized handover. | AC-06, AC-07, AC-08 |
| Project provisioning | Plan a pinned private starter and available targets; show collision or unsupported choice. | AC-01, AC-02, AC-03 |
| Project provisioning | Confirm by authorized owner → reconcile repository and Helios proposal → resume or show blocked progress. | AC-04, AC-05, AC-06, AC-07, AC-08 |
| Project provisioning | Start one authorized starter staging run and use canonical verdict. | AC-09 |
| Incident triage | Normalize authenticated signal, enforce scope and deduplicate replays. | AC-01, AC-02, AC-03 |
| Incident triage | Corroborate version and provenance, link exactly one backlog task; refuse unauthorized link. | AC-04, AC-05, AC-06 |
| Incident triage | Present actionable evidence and test stale/cross-scope input against the real persistence path. | AC-07, AC-08 |
