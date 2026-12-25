# API image (rust-core/T13): the API, the admin commands and the migration Job. Build from the repository root.
FROM rust:1.90.0-bookworm@sha256:3914072ca0c3b8aad871db9169a651ccfce30cf58303e5d6f2db16d1d8a7e58f AS builder
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p olympus-api -p olympus-migrate

FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
COPY --from=builder /src/target/release/olympus-api /usr/local/bin/olympus-api
COPY --from=builder /src/target/release/olympus-admin /usr/local/bin/olympus-admin
COPY --from=builder /src/target/release/olympus-migrate /usr/local/bin/olympus-migrate
USER nonroot
ENTRYPOINT ["/usr/local/bin/olympus-api"]
