FROM node:22-bookworm-slim AS portal
WORKDIR /src/portal
COPY portal/package*.json ./
RUN npm ci
COPY portal/ ./
RUN npm run build

# API image (rust-core/T13): the API, the admin commands and the migration Job. Build from the repository root.
FROM rust:1.90.0-bookworm@sha256:3914072ca0c3b8aad871db9169a651ccfce30cf58303e5d6f2db16d1d8a7e58f AS builder
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p olympus-api -p olympus-migrate

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates && rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 65532 --create-home nonroot
COPY --from=builder /src/target/release/olympus-api /usr/local/bin/olympus-api
COPY --from=builder /src/target/release/olympus-admin /usr/local/bin/olympus-admin
COPY --from=builder /src/target/release/olympus-migrate /usr/local/bin/olympus-migrate
COPY --from=portal /src/portal/dist /opt/olympus/portal
USER nonroot
ENTRYPOINT ["/usr/local/bin/olympus-api"]
