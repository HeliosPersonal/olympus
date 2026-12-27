# Orchestrator image (rust-core/T13). Build from the repository root.
FROM rust:1.90.0-bookworm@sha256:3914072ca0c3b8aad871db9169a651ccfce30cf58303e5d6f2db16d1d8a7e58f AS builder
WORKDIR /src
COPY . .
RUN CARGO_TARGET_DIR=/tmp/olympus-production cargo build --release --locked -p olympus-orchestrator --bin olympus-orchestrator

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates && rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 65532 --create-home nonroot
COPY --from=builder /tmp/olympus-production/release/olympus-orchestrator /usr/local/bin/olympus-orchestrator
USER nonroot
ENTRYPOINT ["/usr/local/bin/olympus-orchestrator"]
