# Queue load measurements (rust-core T11)

Measured on 2026-12-22 on the product code of commit `31cf0d1`, macOS arm64, `postgres:18.6` in Docker on the same machine, `olympus-orchestrator` debug binaries and a fixture executor. No Kubernetes and no agent runtime: Job creation is an `attempt` row of an `agent`, `llm` or `operation` step.

## Fixture

Profile `tests/fixtures/queue-load/profile.json`:

| Key | Value |
|---|---|
| `runs` | 20 |
| `cap` | 6 |
| `workers` | 2 |
| `slots` | 6 |
| `worker_pool_max` | 5 |
| `lease_ms` | 5000 |
| `heartbeat_ms` | 1500 |
| `executor_ms` | 300 |
| `approval_after_ms` | 2000 |
| `approved_runs` | 10 |
| `drain_timeout_ms` | 120000 |

Migrations apply in the order `0200` to `0800`, `1100`, `1110`.

## Results

Ranges over three consecutive runs of the `concurrency` and `recovery` test files. Latency is ready-to-claimed time in milliseconds and includes waiting for a free slot. Connections are the maximum observed for role `olympus_app`, of a role limit of 20, including the two of the test.

| Scenario | High water | Latency count | p50 | p95 | max | Connections | Drain ms | Restarts | Duplicate claims / receipts | Held runs |
|---|---|---|---|---|---|---|---|---|---|---|
| Standard load (seven reports per run) | 6 | 120 | 288-369 | 1591-1623 | 1846-1902 | 12 | 4545-4710 | 0 | 0 / 0 | 0 |
| Upgrade | 6 | 152-153 | 902-1180 | 2873-3467 | 6312-6626 | 12 | 7476-8376 | 1 | 0 / 0 | 0 |
| Unsupported version | 0 | 0 | 0 | 0 | 0 | 7 | 143-152 (time to hold) | 2 | 0 / 0 | 5 |

Not recorded: the restart scenario. `restart_recovers_without_duplicates` failed in all three runs at `crates/olympus-orchestrator/tests/recovery.rs:107`, which expects an error for a late commit while the port returns `Ok(CommitOutcome::Stale)`. It stops before its drain and duplicate checks and writes no report.

## Limits

These numbers describe the local fixture only and make no claim about Helios capacity.

- The executor only sleeps, so step duration, provider limits and Job start time are not represented.
- One machine runs the database, both orchestrators and the sampler.
- The load stops at 20 runs; no higher load and no pool tuning was measured.
