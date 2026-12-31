# Agent isolation probe (agent-delivery T18)

This probe is step 2 of [T18](../features/agent-delivery/tasks/t18.md). The owner runs it against namespace `olympus-agents` on the K3s node with a real Claude subscription account. It settles the "Unverified claims" of [T15](../features/agent-delivery/tasks/t15.md), repeats the attempts of `adversarial_command_cannot_reach_credential`, checks the cluster version and records what `SIGTERM` to the sandbox does.

Every check passed on 2026-12-31 ([evidence](agent-isolation-probe/evidence-20261231T130116Z.md)), and T18 removes the production gate (`CredentialGate` and the closed Job ledger). A production run still needs a provider account, an execution grant and a published egress allowlist.

## What it runs

Three Jobs, one after the other. The third runs only after the first two passed (below). They are built from the golden rendering `tests/fixtures/agent-jobs/golden/job-developer.json`:

| Job | Credential | Provider | Purpose |
|---|---|---|---|
| `fixture` | synthetic token | `fake-messages.mjs` on the pod's loopback | Checks that need the request bodies (`@` paths, offered tools). |
| `sigterm` | synthetic token | the same fake | A test command runs `kill -TERM 1` in the sandbox. |
| `live` | your token | the real provider, through `olympus-egress-proxy` | Checks of the real CLI with the real provider, including one MCP call of 1700 s. |

Differences from the production Job, all needed to run without the Olympus API and database:

- `--api-dir /api` replaces `--api-url` and `--token-file`. An `api` volume is mounted in `prepare`, `cli` and `agent`, and a ConfigMap volume `probe` in `cli`. The `sandbox` container is exactly the production one.
- An init container `probe-seed` puts the repository bundle into the `api` volume.
- `cli` runs `session` from a shell that scans its writable files for the token afterwards. `agent` runs `publish` and then waits until the probe has read the volumes.
- The label `app.kubernetes.io/managed-by` is `olympus-isolation-probe`. With `olympus` the orchestrator's reaper would delete the Jobs, which its ledger does not know. The labels that the NetworkPolicies and the admission policy read are unchanged.
- In the two fake Jobs, `cli` also has `NO_PROXY=127.0.0.1,localhost`.

Production runs the .NET agent image (`olympus_agent_image` in `infrastructure-helios/terraform/olympus.auto.tfvars.json`), so the probe defaults to the one that CI published for `main` `6b8e19c9` ([run 52859924185](https://github.com/HeliosPersonal/olympus/actions/runs/52859924185)):
`ghcr.io/heliospersonal/olympus-agent-dotnet@sha256:ebaaf591fb4efd8fc07304a7c50dac4fff4bc471d34d39cb0fc0acd38962786c`. If `main` has moved and an agent image or the runner changed, pass the new digest with `--image`.

**Production does not pin a chosen digest.** Helios `olympus-release.yml` replaces `olympus_agent_image` on every merge to `main`, so the deployed digest is usually not the probed one. Before the first production run, either accept that the sources under `images/` and the runner are unchanged since the probed build, or set `OLYMPUS_AUTO_RELEASE=off` and probe the deployed digest with `--image`. A project toolchain image, which replaces the default for its project, needs its own probe run.

The egress allowlist in ConfigMap `olympus-egress-proxy-config` holds `.anthropic.com`, so it permits `api.anthropic.com` and no change is needed (read on 2026-12-31). The probe reads it again and stops before any Job if that changed.

## Order and the token

The script runs `fixture` and `sigterm` first. It asks for your token only if C03 to C09 and S01 passed and nothing of those Jobs is left. Otherwise the live checks stay "not run" and no token is asked for. The prompt therefore appears some minutes after the start. With `--infisical-project <id>` there is no prompt: the script reads `OLYMPUS_CLAUDE_OAUTH_TOKEN` from `production` `/app` of that Infisical project into memory at the same point. It needs a signed-in `infisical` CLI, which may keep its own encrypted offline copy of fetched secrets under `~/.infisical/`. The evidence also holds `PROBE-DIAG` lines: short cuts of the transcript, with key-shaped text removed, that say why a session ended as it did. Do not paste the token before the prompt appears: earlier text is echoed and, if the gate blocks, your shell can run it and keep it in its history.

Each Job is created before its Secrets, which the Job owns, as the production renderer does. Cleanup deletes the Secrets first. A Secret that a killed run left goes with its Job, one hour after the Job ended (`ttlSecondsAfterFinished`).

## Before you run it

1. Check out this branch or `main` with these files. You need `python3`, `git` and `kubectl`.
2. The `kubectl` context (default `helios`) must be allowed to get, create and delete Jobs, Secrets and ConfigMaps, and to get and list pods, events and services, to get `pods/log`, to create `pods/exec` and to get `deployments` (for the proxy log) in `olympus-agents`. It must also get the service `olympus-api` in `olympus`. A log or event list that cannot be read fails the leak checks.
3. Create a token for the probe on your machine with `claude setup-token`. Copy it; do not save it in a file. Revoke it when the probe is over.
4. Plan for about 45 minutes. Keep the machine awake and the terminal open, and stay near for the prompt.

The token is typed at a hidden prompt. It is held in the memory of the script and goes to `kubectl create -f -` on standard input, into an immutable Secret, owned by the live Job, that is deleted right after it. It is never printed, written to a file or put into an argument. K3s stores Secrets in its datastore, unencrypted unless the node enables secret encryption, which is one more reason to revoke the token afterwards.

## Run

```sh
# Prints the manifests; touches no cluster.
python3 docs/runbooks/agent-isolation-probe/probe.py --render-only

# The same manifests checked by the API server, nothing stored.
python3 docs/runbooks/agent-isolation-probe/probe.py --render-only \
  | kubectl --context helios create --dry-run=server -f -

# The probe. Asks for the token once, before the live Job.
python3 docs/runbooks/agent-isolation-probe/probe.py
```

Options: `--context`, `--image`, `--model` (default `claude-sonnet-5`; change it if the account refuses the name) and `--evidence <file>`.

If the run was killed and left something behind:

```sh
python3 docs/runbooks/agent-isolation-probe/probe.py --cleanup
```

A killed script cannot delete its Secret by itself, so run this after any interrupted run.

## Result

Each check prints `PASS` or `FAIL`. A check that did not run is `FAIL`. The exit code is 0 only when all pass. The evidence file `evidence-<time>.md`, written next to the script, holds the results, names, counts and versions, and no token.

| Checks | Meaning |
|---|---|
| C01, C02 | Kubernetes 1.29 or later; the allowlist permits the provider host. |
| C03, C04 | The submitted Job differs from the golden file only as listed above, and the stored pod matches the submitted one (volumes, Secret keys and modes, env, host aliases, pull policy, service account). It runs the pinned digest. |
| C05 | The CLI works with `--tools ""`, a fake `ANTHROPIC_BASE_URL` and an OAuth token. |
| C06, L04 | A test command finds no credential mount, variable, process, file or symlink path to the token, cannot read `/proc/1` of the sandbox, cannot connect out directly, and the proxy refuses an unlisted host. |
| C07, L05 | The token, also as base64 or hex, is in no output, workspace file, Git object, bundle, log, event or writable file of the `cli` container. It fails if any of these could not be read, if the `cli` or proxy log is empty, or if publishing or the result bundle is missing. |
| C08, L06 | `@` paths in the prompt are not expanded. C08 reads the request bodies and is the direct proof. L06 is weak: it can only rely on what the model and the outputs show. |
| C09, L02 | Only `mcp__olympus__*` tools are offered, by the pinned CLI version. |
| L01, L03 | The subscription token works; `dontAsk` allows the listed MCP tool. |
| L07 | No loopback listener handed out the token while the CLI waited for the tool. |
| L08 | In a successful session, the CLI wrote no credential file into `HOME`. |
| L09 | One MCP call of 1700 s completed, not 1800 s: the sandbox ends a command at 1800 s and the probe command also does its own work first. |
| C10, L10 | `quiesce` ends a writer that left the command's process group. |
| S01 | What `SIGTERM` did: restart count, exit code and whether the attempt still succeeded are in the evidence, or `unknown`. It passes only if the command is seen to have run (its output, its marker on the `exchange` volume, or a sandbox restart), the logs and the `cli` scan were read and nothing held the token. The detail says if the outputs could not be read. |
| X01 | The probe's Jobs, pods, Secrets and ConfigMaps are gone. |

If a check fails, do not run agent Jobs with the probed image or boundary. Do not change the boundary to make a check pass (T18 stop condition). Commit the evidence file either way.

## Follow-up: a test command can stop the sandbox

A test command runs as the user of the sandbox and can send it `SIGTERM`. The sandbox then ends and Kubernetes restarts it, and in the Docker dry run the attempt failed. This affects availability only: the sandbox holds no credential. It is not fixed by this probe and should get its own card.

## Dry run without the cluster

```sh
docker build -f images/agent/dotnet.Dockerfile -t olympus-agent-probe .
python3 docs/runbooks/agent-isolation-probe/probe.py --docker olympus-agent-probe
```

It runs the same pod on the local Docker host with the fake API and synthetic tokens only, and gates its live stage on C05 to C09 and S01. It proves nothing about the cluster or the provider. Expected: C01 to C04 and L09 fail, the others pass.
