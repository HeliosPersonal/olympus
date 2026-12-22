# Agent Job image (agent-delivery/T3). Build from the repository root.
# A change here or to cli-versions.json reruns calibration: see calibration-lock.json.
FROM rust:1.90.0-bookworm@sha256:3914072ca0c3b8aad871db9169a651ccfce30cf58303e5d6f2db16d1d8a7e58f AS builder
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p olympus-runner

FROM node:22-bookworm-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates git \
    && rm -r /var/lib/apt/lists
RUN useradd --uid 10001 --create-home --home-dir /home/agent agent
COPY images/agent/cli-versions.json /usr/local/share/olympus/cli-versions.json
RUN npm install -g "$(node -p 'const c = require("/usr/local/share/olympus/cli-versions.json").claude_code; `${c.package}@${c.version}`')"
COPY --from=builder /src/target/release/olympus-runner /usr/local/bin/olympus-runner
RUN mkdir /work && chown agent:agent /work
ENV DISABLE_AUTOUPDATER=1
WORKDIR /work
USER 10001
ENTRYPOINT ["/usr/local/bin/olympus-runner"]
