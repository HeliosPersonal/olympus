# Queue load measurements (rust-core T11)

Measured on 2026-12-22 on commit `fc858b7`, macOS arm64, `postgres:18.6` in Docker on the same machine, `olympus-orchestrator` debug binaries and a fixture executor. No Kubernetes and no agent runtime: Job creation is an `attempt` row of an `agent`, `llm` or `operation` step.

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
| Standard load (seven reports per run) | 6 | 120 | 289-324 | 1592-1628 | 1864-1912 | 12 | 4614-4686 | 0 | 0 / 0 | 0 |
| Restart (one worker killed) | 6 | 122-124 | 305-517 | 2533-4762 | 5718-5981 | 11 | 7577-7927 | 1 | 0 / 0 | 0 |
| Upgrade | 6 | 153-156 | 940-1310 | 3393-5777 | 6213-7002 | 12 | 8352-10677 | 1 | 0 / 0 | 0 |
| Unsupported version | 0 | 0 | 0 | 0 | 0 | 6-11 | 144-193 (time to hold) | 2 | 0 / 0 | 5 |

All 15 `concurrency`, 8 `recovery`, 5 `held_runs` and 4 `abandoned_claims` tests passed in each of the three runs. In the restart scenario the surviving worker reclaimed every abandoned claim within 5200 ms of its lease expiry, and a late commit of the killed worker was answered as stale.

## Limits

These numbers describe the local fixture only and make no claim about Helios capacity.

- The executor only sleeps, so step duration, provider limits and Job start time are not represented.
- One machine runs the database, both orchestrators and the sampler.
- The load stops at 20 runs; no higher load and no pool tuning was measured.
