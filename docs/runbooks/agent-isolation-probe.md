# Agent isolation probe (agent-delivery T18)

This probe is step 2 of [T18](../features/agent-delivery/tasks/t18.md). The owner runs it against namespace `olympus-agents` on the K3s node with a real Claude subscription account. It settles the "Unverified claims" of [T15](../features/agent-delivery/tasks/t15.md), repeats the attempts of `adversarial_command_cannot_reach_credential`, checks the cluster version and records what `SIGTERM` to the sandbox does.

The production `CredentialGate` stays closed. It is removed by a later pull request, and only if every check passes.

## What it runs

Three Jobs, one after the other, built from the golden rendering `tests/fixtures/agent-jobs/golden/job-developer.json`:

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

The image is the one that CI published for `main` `6b8e19c9` ([run 52859924185](https://github.com/HeliosPersonal/olympus/actions/runs/52859924185)):
`ghcr.io/heliospersonal/olympus-agent@sha256:4b551a99e1c1afbb55f03d0b7abebed814849531be07acb57455eaab82a66b54`. If `main` has moved and the agent image or the runner changed, pass the new digest with `--image`.

The egress allowlist in ConfigMap `olympus-egress-proxy-config` holds `.anthropic.com`, so it permits `api.anthropic.com` and no change is needed (read on 2026-12-31). The probe reads it again and stops before any Job if that changed.

## Before you run it

1. Check out this branch or `main` with these files. You need `python3`, `git` and `kubectl`.
2. The `kubectl` context (default `helios`) must be allowed to get, create and delete Jobs, Secrets and ConfigMaps, and to get pod logs and exec into pods in `olympus-agents`. It must also get the service `olympus-api` in `olympus`.
3. Create a token for the probe on your machine with `claude setup-token`. Copy it; do not save it in a file. Revoke it when the probe is over.
4. Plan for about 45 minutes. Keep the machine awake and the terminal open.

The token is typed at a hidden prompt. It is held in the memory of the script and goes to `kubectl create -f -` on standard input, into an immutable Secret that is deleted right after the live Job. It is never printed, written to a file or put into an argument. K3s stores Secrets in its datastore, unencrypted unless the node enables secret encryption, which is one more reason to revoke the token afterwards.

## Run

```sh
# Prints the manifests; touches no cluster.
python3 docs/runbooks/agent-isolation-probe/probe.py --render-only

# The same manifests checked by the API server, nothing stored.
python3 docs/runbooks/agent-isolation-probe/probe.py --render-only \
  | kubectl --context helios create --dry-run=server -f -

# The probe. Asks for the token once.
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
| C03, C04 | The stored pod matches the production rendering; it runs the pinned digest. |
| C05 | The CLI works with `--tools ""`, a fake `ANTHROPIC_BASE_URL` and an OAuth token. |
| C06, L04 | A test command finds no credential mount, variable, process, file or symlink path to the token, cannot read `/proc/1` of the sandbox, cannot connect out directly, and the proxy refuses an unlisted host. |
| C07, L05 | The token, also as base64 or hex, is in no output, workspace file, Git object, bundle, log, event or writable file of the `cli` container. |
| C08, L06 | `@` paths in the prompt are not expanded. C08 reads the request bodies. L06 can only rely on what the model and the outputs show. |
| C09, L02 | Only `mcp__olympus__*` tools are offered, by the pinned CLI version. |
| L01, L03 | The subscription token works; `dontAsk` allows the listed MCP tool. |
| L07 | No loopback listener handed out the token while the CLI waited for the tool. |
| L08 | The CLI wrote no credential file into `HOME`. |
| L09 | One MCP call of 1700 s completed. The sandbox limit is 1800 s. |
| C10, L10 | `quiesce` ends a writer that left the command's process group. |
| S01 | What `SIGTERM` did: restart count, exit code and whether the attempt still succeeded are in the evidence. It passes when this was observed and nothing held the token. |
| X01 | The probe's Jobs, pods, Secrets and ConfigMaps are gone. |

If a check fails, the gate stays closed. Do not change the boundary to make a check pass (T18 stop condition). Commit the evidence file either way.

## Dry run without the cluster

```sh
docker build -f images/agent/Dockerfile -t olympus-agent-probe .
python3 docs/runbooks/agent-isolation-probe/probe.py --docker olympus-agent-probe
```

It runs the same pod on the local Docker host with the fake API and synthetic tokens only. It proves nothing about the cluster or the provider. Expected: C01 to C04 and L09 fail as not run, the others pass.
