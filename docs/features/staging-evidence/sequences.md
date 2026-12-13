# Sequences — staging-evidence

## Runtime and recovery

```mermaid
sequenceDiagram
participant Worker
participant GitHub
participant Store
participant Smoke
participant Telemetry
Worker->>Store: Persist immutable ReleaseTarget and delivery key
Worker->>GitHub: Dispatch or correlate authorized workflow
GitHub-->>Worker: signal or repeated callback
Worker->>GitHub: Read authoritative workflow result
Worker->>Store: Authenticate and match producer, target, commit, image digest and generation
alt Mismatch or missing rollout
  Worker->>Store: Append blocking finding
else Rollout matches
  Worker->>Smoke: Execute the approved versioned project profile
  Smoke-->>Worker: Assertions and evidence ref
  Worker->>Telemetry: Collect bounded samples for the pinned digest and generation
  alt Identity changes or coverage is incomplete
    Worker->>Store: Mark inconclusive or superseded and append finding
  else Candidate remains verified with complete healthy coverage
    Worker->>Store: Store immutable ready verdict and handoff reference
  end
end
```

Covers AC-01 through AC-10 with state and failure cases in [test-plan.md](test-plan.md).

## ST-1 — Pin intent, authenticate evidence and reconcile the rollout

```mermaid
sequenceDiagram
    participant W as Delivery worker
    participant Store as Delivery store
    participant CI as Authorized CI workflow
    participant Intake as Authenticated evidence intake
    W->>Store: Record intent by operation key, target revision, source SHA and digest
    alt Exact replay
        Store-->>W: Return the existing candidate and original target revision
    else New valid intent
        Store-->>W: Reserve one dispatch operation
        W->>CI: Dispatch exact desired commit for the pinned target
    end
    alt Callback replay or lost response
        W->>CI: Look up the recorded operation and authoritative workflow run
        CI-->>W: Existing workflow-run identity or explicit uncertainty
        W->>Store: Reuse that run or hold pending reconciliation
    end
    CI->>Intake: Submit authenticated evidence with producer provenance
    alt Missing provenance, wrong project, environment, desired commit or workflow run
        Intake-->>CI: Deny and leave run unchanged
    else Read-only UI projection submitted as authority
        Intake-->>CI: Reject the projection as evidence input
    else Matching authentic envelope
        Intake->>Store: Record scoped workflow and rollout evidence
        alt Observed digest missing or different despite green CI
            Intake->>Store: Record mismatch or unknown and deny readiness
        else Exact observed digest and generation
            Intake->>Store: Allow smoke evaluation for the pinned deployment
        end
    end
```

## ST-2 — Smoke, observe and publish a scoped verdict

```mermaid
sequenceDiagram
    actor Owner
    actor Other as Unrelated reader
    participant W as Verifier
    participant J as Learner journey
    participant T as Deployment and telemetry
    participant Store as Evidence and verdict store
    participant UI as Scoped run endpoint
    W->>T: Confirm current digest and target generation before smoke
    W->>J: Run exact smoke profile using isolated identity
    alt Missing or changed binding, failed step or mismatched candidate
        W->>Store: Record failed or blocked smoke with redacted assertions
    else Smoke profile and all assertions match
        J-->>W: Profile revision, digest, generation and redacted per-step assertions
        loop Policy window, also after collector recovery
            W->>T: Read scoped timestamped observations and observed generation
            W->>Store: Store unique eligible samples and cursor for the pinned window
        end
        W->>T: Recheck authoritative digest and generation at finalization
        alt Candidate or generation changed at any point
            W->>Store: Record superseded verdict and linked finding
        else Required signals missing, stale or verification unavailable
            W->>Store: Record inconclusive coverage and linked finding
        else Complete coverage but unhealthy observation
            W->>Store: Record failed window and linked finding
        else Complete healthy window, unchanged candidate and verified smoke
            W->>Store: Persist immutable ready verdict and promotion reference
        end
    end
    Owner->>UI: Open exact run from task
    UI-->>Owner: Digest, target, workflow run, smoke, observation, costs and redacted findings
    Note over Store,UI: A failed, superseded or inconclusive verdict has no promotion reference
    Other->>UI: Request unrelated run evidence
    UI-->>Other: Deny outside project scope
```

## ST-3 — Execute fixture and opt-in live verification separately

```mermaid
sequenceDiagram
    actor Operator
    participant Gate as Verification gate
    participant F as Local staging fixture
    participant Live as Approved live staging integration
    Gate->>F: Always run synthetic end-to-end success and failure cases
    F-->>Gate: Fixture verdict and evidence labeled synthetic
    Operator->>Gate: Request a live check for the specified staging binding
    alt Missing access, endpoint, data or other verified binding
        Gate-->>Operator: Explicitly report live gate blocked or skipped; fixture is not a live pass
    else Live check explicitly enabled with verified bindings
        Gate->>Live: Exercise scoped live staging and collect exact evidence
        Live-->>Gate: Independently attributed live result
    end
```

| Story | Acceptance | Sequence and branch |
|---|---|---|
| US-01 | AC-01 | ST-1 exact intent replay keeps the original candidate and target revision. |
| US-01 | AC-02 | ST-1 rejects incomplete or wrong-scope evidence and rejects using UI projection as intake. |
| US-02 | AC-03 | ST-1 correlates an existing workflow before any new dispatch and holds on uncertainty. |
| US-02 | AC-04 | ST-1 denies readiness for missing or different observed digest, including successful CI. |
| US-03 | AC-05 | ST-2 verifies versioned isolated smoke, redacts per-step assertions and blocks invalid profile or binding. |
| US-03 | AC-10 | ST-3 always runs fixtures and independently reports live gate outcomes and missing access. |
| US-04 | AC-06 | ST-2 resumes and deduplicates unique timestamped observations; replacement invalidates the window. |
| US-04 | AC-07 | ST-2 rechecks identity at finalization and distinguishes ready, failed, inconclusive and superseded outcomes. |
| US-05 | AC-08 | ST-2 scoped reader receives exact evidence. An unrelated reader is denied and non-ready output has no promotion reference. |
| US-05 | AC-09 | ST-2 task drill-down includes digest, target, workflow, rollout, smoke, window, costs and redacted reasons. |
