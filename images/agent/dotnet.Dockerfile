# Agent Job image with the .NET SDK (agent-delivery/T13). Build from the repository root.
# Repeats images/agent/Dockerfile and adds the SDK; a test keeps the shared lines equal.
FROM rust:1.90.0-bookworm@sha256:3914072ca0c3b8aad871db9169a651ccfce30cf58303e5d6f2db16d1d8a7e58f AS builder
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p olympus-runner

FROM mcr.microsoft.com/dotnet/sdk:10.0@sha256:20ea3ff66cb468380b277c332b64cf816a385e44179a11f43fbd9385de4b0f60 AS dotnet

FROM node:22-bookworm-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates git libicu72 libssl3 zlib1g libstdc++6 \
    && rm -r /var/lib/apt/lists
RUN useradd --uid 10001 --create-home --home-dir /home/agent agent
COPY images/agent/cli-versions.json /usr/local/share/olympus/cli-versions.json
RUN npm install -g "$(node -p 'const c = require("/usr/local/share/olympus/cli-versions.json").claude_code; `${c.package}@${c.version}`')"
COPY --from=dotnet /usr/share/dotnet /usr/share/dotnet
RUN ln -s /usr/share/dotnet/dotnet /usr/bin/dotnet
COPY --from=builder /src/target/release/olympus-runner /usr/local/bin/olympus-runner
RUN mkdir /work && chown agent:agent /work
ENV DISABLE_AUTOUPDATER=1
ENV NUGET_PACKAGES=/work/.nuget/packages DOTNET_CLI_HOME=/work/.dotnet DOTNET_ROOT=/usr/share/dotnet \
    DOTNET_NOLOGO=1 DOTNET_CLI_TELEMETRY_OPTOUT=1 NUGET_CERT_REVOCATION_MODE=offline
WORKDIR /work
USER 10001
ENTRYPOINT ["/usr/local/bin/olympus-runner"]
