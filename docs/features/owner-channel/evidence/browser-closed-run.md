# Browser-closed run steered from Telegram (T7, AC-07)

## Fixture

- Command: `tools/sdd/postgres-fixture.sh cargo test -p olympus-api --test owner_channel_e2e -- --nocapture`
- Disposable PostgreSQL 18.6 container started by the fixture script (Docker).
- Real router and polling gateway, fake Bot API on loopback, manual clock. No live Telegram, no secret.
- Test: `crates/olympus-api/tests/owner_channel_e2e.rs`, test `browser_closed_run_is_steered_only_from_telegram`.
- Result of the recorded run: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.42s`.

## Timeline

The timeline is two separately ordered lists: first the execution history (by its `seq`), then the audit events (by their `seq`). The number before each `TIMELINE` line is its position in the printed sequence, so it does not imply a time order across the two lists.

```text
IDS task=01a2a9de-ad62-70d6-8deb-834d3fc36592 run=01a2a9de-ad6e-77ef-8ac4-77a283b69b69 approval_step=01a2a9de-ad73-730f-9872-9b6a1f2b8ed5 messages=2,4,6,8,9,10,14,15,16,17
TIMELINE 1 workflow.run.created owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 2 workflow.step.ready owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 3 workflow.step.claimed orchestrator:worker
TIMELINE 4 workflow.receipt.recorded orchestrator:worker
TIMELINE 5 workflow.step.succeeded orchestrator:worker
TIMELINE 6 workflow.step.ready orchestrator:worker
TIMELINE 7 workflow.step.claimed orchestrator:worker
TIMELINE 8 workflow.receipt.recorded orchestrator:worker
TIMELINE 9 workflow.step.succeeded orchestrator:worker
TIMELINE 10 workflow.step.ready orchestrator:worker
TIMELINE 11 workflow.step.ready orchestrator:worker
TIMELINE 12 workflow.step.claimed orchestrator:worker
TIMELINE 13 workflow.receipt.recorded orchestrator:worker
TIMELINE 14 workflow.run.resumed system
TIMELINE 15 workflow.timer.fired system
TIMELINE 16 workflow.step.claimed orchestrator:worker
TIMELINE 17 workflow.receipt.recorded orchestrator:worker
TIMELINE 18 workflow.step.succeeded orchestrator:worker
TIMELINE 19 workflow.step.claimed orchestrator:worker
TIMELINE 20 workflow.receipt.recorded orchestrator:worker
TIMELINE 21 workflow.step.succeeded orchestrator:worker
TIMELINE 22 workflow.step.ready orchestrator:worker
TIMELINE 23 workflow.step.claimed orchestrator:worker
TIMELINE 24 workflow.receipt.recorded orchestrator:worker
TIMELINE 25 workflow.step.succeeded orchestrator:worker
TIMELINE 26 workflow.step.ready orchestrator:worker
TIMELINE 27 workflow.step.claimed orchestrator:worker
TIMELINE 28 workflow.receipt.recorded orchestrator:worker
TIMELINE 29 workflow.step.succeeded orchestrator:worker
TIMELINE 30 workflow.step.ready orchestrator:worker
TIMELINE 31 workflow.step.claimed orchestrator:worker
TIMELINE 32 workflow.receipt.recorded orchestrator:worker
TIMELINE 33 workflow.step.succeeded orchestrator:worker
TIMELINE 34 workflow.step.ready orchestrator:worker
TIMELINE 35 workflow.step.claimed orchestrator:worker
TIMELINE 36 workflow.receipt.recorded orchestrator:worker
TIMELINE 37 workflow.step.rejected orchestrator:worker
TIMELINE 38 workflow.rework.started orchestrator:worker
TIMELINE 39 workflow.step.claimed orchestrator:worker
TIMELINE 40 workflow.receipt.recorded orchestrator:worker
TIMELINE 41 workflow.step.succeeded orchestrator:worker
TIMELINE 42 workflow.step.ready orchestrator:worker
TIMELINE 43 workflow.step.claimed orchestrator:worker
TIMELINE 44 workflow.receipt.recorded orchestrator:worker
TIMELINE 45 workflow.step.succeeded orchestrator:worker
TIMELINE 46 workflow.step.ready orchestrator:worker
TIMELINE 47 workflow.step.claimed orchestrator:worker
TIMELINE 48 workflow.receipt.recorded orchestrator:worker
TIMELINE 49 workflow.step.succeeded orchestrator:worker
TIMELINE 50 workflow.step.ready orchestrator:worker
TIMELINE 51 workflow.step.claimed orchestrator:worker
TIMELINE 52 workflow.receipt.recorded orchestrator:worker
TIMELINE 53 workflow.step.succeeded orchestrator:worker
TIMELINE 54 workflow.step.ready orchestrator:worker
TIMELINE 55 workflow.step.claimed orchestrator:worker
TIMELINE 56 workflow.receipt.recorded orchestrator:worker
TIMELINE 57 workflow.step.rejected orchestrator:worker
TIMELINE 58 workflow.rework.started orchestrator:worker
TIMELINE 59 workflow.step.claimed orchestrator:worker
TIMELINE 60 workflow.receipt.recorded orchestrator:worker
TIMELINE 61 workflow.step.succeeded orchestrator:worker
TIMELINE 62 workflow.step.ready orchestrator:worker
TIMELINE 63 workflow.step.claimed orchestrator:worker
TIMELINE 64 workflow.receipt.recorded orchestrator:worker
TIMELINE 65 workflow.step.succeeded orchestrator:worker
TIMELINE 66 workflow.step.ready orchestrator:worker
TIMELINE 67 workflow.step.claimed orchestrator:worker
TIMELINE 68 workflow.receipt.recorded orchestrator:worker
TIMELINE 69 workflow.step.succeeded orchestrator:worker
TIMELINE 70 workflow.step.ready orchestrator:worker
TIMELINE 71 workflow.step.claimed orchestrator:worker
TIMELINE 72 workflow.receipt.recorded orchestrator:worker
TIMELINE 73 workflow.step.succeeded orchestrator:worker
TIMELINE 74 workflow.step.ready orchestrator:worker
TIMELINE 75 workflow.step.claimed orchestrator:worker
TIMELINE 76 workflow.receipt.recorded orchestrator:worker
TIMELINE 77 workflow.step.rejected orchestrator:worker
TIMELINE 78 workflow.rework.started orchestrator:worker
TIMELINE 79 workflow.step.claimed orchestrator:worker
TIMELINE 80 workflow.receipt.recorded orchestrator:worker
TIMELINE 81 workflow.step.succeeded orchestrator:worker
TIMELINE 82 workflow.step.ready orchestrator:worker
TIMELINE 83 workflow.step.claimed orchestrator:worker
TIMELINE 84 workflow.receipt.recorded orchestrator:worker
TIMELINE 85 workflow.step.succeeded orchestrator:worker
TIMELINE 86 workflow.step.ready orchestrator:worker
TIMELINE 87 workflow.step.claimed orchestrator:worker
TIMELINE 88 workflow.receipt.recorded orchestrator:worker
TIMELINE 89 workflow.step.succeeded orchestrator:worker
TIMELINE 90 workflow.step.ready orchestrator:worker
TIMELINE 91 workflow.step.claimed orchestrator:worker
TIMELINE 92 workflow.receipt.recorded orchestrator:worker
TIMELINE 93 workflow.step.succeeded orchestrator:worker
TIMELINE 94 workflow.step.ready orchestrator:worker
TIMELINE 95 workflow.step.claimed orchestrator:worker
TIMELINE 96 workflow.receipt.recorded orchestrator:worker
TIMELINE 97 workflow.step.blocked orchestrator:worker
TIMELINE 98 workflow.run.blocked orchestrator:worker
TIMELINE 99 workflow.run.rerun_started owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 100 workflow.step.claimed orchestrator:worker
TIMELINE 101 workflow.receipt.recorded orchestrator:worker
TIMELINE 102 workflow.step.succeeded orchestrator:worker
TIMELINE 103 workflow.step.ready orchestrator:worker
TIMELINE 104 workflow.step.claimed orchestrator:worker
TIMELINE 105 workflow.receipt.recorded orchestrator:worker
TIMELINE 106 workflow.step.succeeded orchestrator:worker
TIMELINE 107 workflow.step.ready orchestrator:worker
TIMELINE 108 workflow.step.claimed orchestrator:worker
TIMELINE 109 workflow.receipt.recorded orchestrator:worker
TIMELINE 110 workflow.step.succeeded orchestrator:worker
TIMELINE 111 workflow.step.ready orchestrator:worker
TIMELINE 112 workflow.step.claimed orchestrator:worker
TIMELINE 113 workflow.receipt.recorded orchestrator:worker
TIMELINE 114 workflow.step.succeeded orchestrator:worker
TIMELINE 115 workflow.step.ready orchestrator:worker
TIMELINE 116 workflow.step.claimed orchestrator:worker
TIMELINE 117 workflow.step.waiting orchestrator:worker
TIMELINE 118 telegram.channel.state_changed machine:owner-channel
TIMELINE 119 telegram.command.executed owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 120 capacity.agent_jobs.changed owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 121 telegram.command.executed owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 122 capacity.agent_jobs.changed owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 123 telegram.command.executed owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 124 telegram.action.applied owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 125 telegram.command.executed owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
TIMELINE 126 telegram.action.applied owner:01a2a9de-ad1b-74a9-a77c-0231125ae05d
SKIPPED live Telegram coverage: owner-gated
```

## Not covered

- Live Telegram (the bot API is the fake; no real chat).
- Phone browser and the portal approval link of AC-06 (T6).
- Portal approval, rollback and deploy: the run stops at the waiting `approval` step.
- Real provider quota signals (the quota park is scripted).
- The orchestrator process (the claim loop runs in the test through the postgres engine).
