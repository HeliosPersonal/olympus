# Olympus

Olympus is the platform for developing, releasing and maintaining projects on Helios.

| Area | Start here |
|---|---|
| Current status | [Project status (Ukrainian)](docs/status.md) |
| Product and rollout | [PRD](docs/prd.md), [roadmap](docs/roadmap.md) and [product acceptance](docs/product-acceptance.md) |
| Architecture | [AD](docs/ad.md), [owner decisions](docs/architecture-decisions.md), [Telegram control design](docs/telegram-control.md) and [current system map](docs/architecture-map.md) |
| Task queue | [Implementation sequence](docs/implementation-plan.md) and [active registry](docs/implementation-queue.json) |
| SDD packages | [Feature specs, SADs, test plans, cards and trackers](docs/features/) |
| SDD execution | [Before implementation](docs/pre-implementation.md), [SDD guide](docs/sdd-operating-guide.md) and [task resolver](tools/sdd/) |
| Phase 0 | [Foundation evidence and OpenObserve](docs/foundation/README.md) |
| Portal baseline | [Run the interactive prototype](portal/README.md) |

To continue development, open Claude Code or Codex in this repository and ask it to continue by the tasks. It follows [AGENTS.md](AGENTS.md) and picks the next card with `node tools/sdd/task-route.js next`.

## Run and check

The Rust workspace needs Docker for its disposable PostgreSQL.

```sh
tools/sdd/postgres-fixture.sh cargo xtask check   # format, clippy, architecture rules, tests
cargo xtask arch                                  # architecture rules only
node --test tools/sdd/task-route.test.js          # task routing and card manifests
```

The Azure Blob compatibility tests also need the Azurite fixture (`tests/fixtures/azurite/compose.yaml`). See [CI](docs/ci.md), [Rust architecture rules](docs/rust-architecture.md) and the [portal](portal/README.md).
