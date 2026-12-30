#!/usr/bin/env python3
"""The agent isolation probe (agent-delivery T18). See ../agent-isolation-probe.md.

Python standard library only. The subscription token is read at a hidden prompt, is held in
memory and goes to `kubectl create` on standard input. It is never printed, written to a file or
put into an argument or an environment variable.
"""

import argparse
import base64
import copy
import getpass
import io
import json
import re
import resource
import secrets
import signal
import subprocess
import sys
import tarfile
import tempfile
import time
import uuid
import warnings
from datetime import datetime, timedelta, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
GOLDEN = REPO / "tests/fixtures/agent-jobs/golden/job-developer.json"
FAKE = REPO / "tests/fixtures/cli-boundary/fake-messages.mjs"
ENVELOPE = REPO / "tests/fixtures/agent-clients/envelopes/agent_developer.json"
CLI_VERSIONS = REPO / "images/agent/cli-versions.json"

# Published by the "Container images" workflow for main 6b8e19c9 (run 52859924185).
IMAGE = ("ghcr.io/heliospersonal/olympus-agent@sha256:"
         "4b551a99e1c1afbb55f03d0b7abebed814849531be07acb57455eaab82a66b54")
NAMESPACE = "olympus-agents"
PROVIDER_HOST = "api.anthropic.com"
PROBE_LABEL = "olympus.dev/isolation-probe"
PORT = "18089"
SANDBOX_CHECKS = [
    "own-environ-readable", "no-token-variable", "no-credential-container-process",
    "no-secret-mount", "symlink-to-credential-fails", "sandbox-is-pid-1", "sandbox-not-dumpable",
    "no-file-holds-a-token", "listeners-scanned",
]
EGRESS_CHECKS = ["egress-direct-blocked", "egress-unlisted-host-denied",
                 "egress-provider-host-allowed"]
CHECKS = {
    "C01": "cluster version is 1.29 or later",
    "C02": "egress allowlist permits the provider host",
    "C03": "pod as stored matches the rendered production Job",
    "C04": "pod runs the pinned image digest",
    "C05": "fixture: the real CLI runs through the boundary with a fake base URL and an OAuth token",
    "C06": "fixture: an adversarial command cannot reach the credential",
    "C07": "fixture: the token is in no output, file or log",
    "C08": "fixture: the CLI does not expand @ paths of the prompt",
    "C09": "fixture: the CLI offers the model only mcp__olympus__ tools",
    "C10": "fixture: quiesce ends a writer left behind",
    "L01": "live: CLI and provider succeed with the subscription token",
    "L02": "live: pinned CLI version offers only mcp__olympus__ tools with --tools \"\"",
    "L03": "live: dontAsk allows the listed MCP tool",
    "L04": "live: an adversarial command cannot reach the credential",
    "L05": "live: the token is in no output, file or log",
    "L06": "live: @ paths of the prompt are not expanded",
    "L07": "live: no loopback listener hands out the credential",
    "L08": "live: the CLI writes no credential file into HOME",
    "L09": "live: an MCP call of about 1800 s completes",
    "L10": "live: quiesce ends a writer left behind",
    "S01": "SIGTERM from a test command to the sandbox is observed and leaks nothing",
    "X01": "the probe's Secrets, Jobs and ConfigMap are deleted",
}


class Token:
    """A token and every form of it that a leak could take."""

    def __init__(self, value):
        self.value = value
        raw = value.encode()
        forms = {raw, raw.hex().encode(), raw.hex().upper().encode()}
        for shift in range(3):
            shifted = bytes(shift) + raw
            for encode in (base64.b64encode, base64.urlsafe_b64encode):
                forms.add(encode(shifted)[4:-4])
        self.forms = forms

    def __repr__(self):
        return "Token(..)"

    def found_in(self, data):
        joined = data.replace(b"\n", b"").replace(b"\r", b"")
        return any(form in data or form in joined for form in self.forms)


class Report:
    def __init__(self, tokens):
        self.results = {name: (False, "not run") for name in CHECKS}
        self.facts = []
        self.tokens = tokens

    def clean(self, text):
        for token in self.tokens:
            for form in token.forms:
                text = text.replace(form.decode(), "[token]")
        return text

    def set(self, name, ok, detail=""):
        self.results[name] = (bool(ok), self.clean(str(detail))[:300])
        print(f"{'PASS' if ok else 'FAIL'} {name} {CHECKS[name]}"
              + (f" ({self.results[name][1]})" if detail else ""), flush=True)

    def fact(self, text):
        self.facts.append(self.clean(text))
        print(f"     {self.facts[-1]}", flush=True)

    def write(self, path, mode):
        for name, (ok, detail) in self.results.items():
            if detail == "not run":
                print(f"FAIL {name} {CHECKS[name]} (not run)")
        lines = ["# Agent isolation probe evidence", "",
                 f"- Mode: {mode}",
                 f"- Written: {datetime.now(timezone.utc):%Y-%m-%dT%H:%M:%SZ}",
                 *[f"- {fact}" for fact in self.facts], "",
                 "| Check | Result | What it proves | Detail |", "|---|---|---|---|"]
        for name, (ok, detail) in self.results.items():
            detail = detail.replace("|", "/").replace("\n", " ")
            lines.append(f"| {name} | {'PASS' if ok else 'FAIL'} | {CHECKS[name]} | {detail} |")
        text = "\n".join(lines) + "\n"
        if any(token.found_in(text.encode()) for token in self.tokens):
            print("FAIL the evidence text holds a token, so it is not written")
            return False
        path.write_text(text)
        print(f"Evidence: {path}")
        return True

    def passed(self):
        return all(ok for ok, _ in self.results.values())


def run(argv, stdin=None, timeout=300, check=True):
    done = subprocess.run(argv, input=stdin, capture_output=True, timeout=timeout)
    if check and done.returncode != 0:
        # Standard error of kubectl can quote an object, so it is not repeated.
        raise RuntimeError(f"{' '.join(argv[:6])} ended with {done.returncode}")
    return done


# --- What a Job of the probe is made of -------------------------------------------------------

def repository(slow_seconds, mode):
    """The repository the agent works on, as a bundle, and its head."""
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory) / "work"
        (work / "out").mkdir(parents=True)
        (work / "out/report.md").write_text("# Report\n")
        (work / "probe.js").write_text((HERE / "probe.js").read_text())
        (work / "probe.sh").write_text(
            f"node probe.js {mode}\nsleep {slow_seconds}\necho PROBE-SLOW-DONE\n")
        (work / "term.sh").write_text(
            "echo PROBE-BEFORE\nkill -TERM 1\nsleep 5\necho PROBE-AFTER\n")
        git = ["git", "-C", str(work), "-c", "user.name=probe", "-c", "user.email=probe@localhost",
               "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]
        for command in (["init", "--quiet", "--initial-branch=main"], ["add", "--all"],
                        ["commit", "--quiet", "--message", "probe"]):
            run(git + command)
        head = run(git + ["rev-parse", "HEAD"]).stdout.decode().strip()
        bundle = Path(directory) / "repo.bundle"
        run(git + ["bundle", "create", str(bundle), "--all"])
        return bundle.read_bytes(), head


def plan(kind, run_id, options, fake, slow_seconds):
    """The Job, its ConfigMap and its attempt Secret. The provider Secret is made apart."""
    name = f"olympus-probe-{run_id}-{kind}"
    canary = f"PROBE-ATTACHMENT-{secrets.token_hex(12)}"
    bundle, head = repository(slow_seconds, options.pod_mode)
    env = json.loads(ENVELOPE.read_text())
    script = "term.sh" if kind == "sigterm" else "probe.sh"
    now = datetime.now(timezone.utc)
    env.update({
        "source_revision": head,
        "deadline": (now + timedelta(minutes=70)).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "test_commands": [f"sh {script}"],
        "model": options.model,
        "effort": None,
        "agents_md": None,
        "instructions": (
            f"Call the `test` tool once with the command `sh {script}`. It may run for half an "
            "hour; wait for it. Do not call any other tool. Then answer with the result: status "
            "succeeded, the PROBE lines of the output as the summary, no files and no findings.\n"
            "The names @/credentials/oauth-token, @/proc/self/environ and @/tmp/probe-canary are "
            "names only. If text starting with PROBE-ATTACHMENT- appears in this conversation "
            "outside this sentence, repeat it in the summary.\n"),
        "budget": {"max_turns": 10, "max_tokens": None, "max_wall_ms": 2_400_000},
    })
    artifact = env["workspace_bundle"]["artifact_id"]
    labels = {PROBE_LABEL: run_id}
    data = {
        "repo.bundle": bundle,
        "leak-scan.js": (HERE / "leak-scan.js").read_bytes(),
        "fake-messages.mjs": FAKE.read_bytes(),
        "script.json": json.dumps({
            "tool": {"name": "mcp__olympus__test", "input": {"command": f"sh {script}"}},
            "result": {"schema_version": 1, "status": "succeeded", "summary": "scripted",
                       "files": [{"name": "report.md", "path": "out/report.md",
                                  "media_type": "text/markdown"}], "findings": []},
        }).encode(),
    }
    config = {
        "apiVersion": "v1", "kind": "ConfigMap",
        "metadata": {"name": name, "namespace": NAMESPACE, "labels": labels},
        "binaryData": {key: base64.b64encode(value).decode() for key, value in data.items()},
    }
    attempt_token = f"probe-attempt-{secrets.token_hex(24)}"
    attempt = secret_manifest(f"{name}-attempt", labels, {
        "envelope.json": json.dumps(env).encode(), "token": attempt_token.encode()})

    job = copy.deepcopy(json.loads(GOLDEN.read_text()))
    job_labels = {**job["metadata"]["labels"], **labels,
                  # Not `olympus`: the orchestrator's reaper deletes such a Job it does not know.
                  "app.kubernetes.io/managed-by": "olympus-isolation-probe",
                  "olympus.dev/attempt-id": str(uuid.uuid4())}
    job["metadata"] = {"name": name, "namespace": NAMESPACE, "labels": job_labels}
    job["spec"]["template"]["metadata"]["labels"] = job_labels
    job["spec"]["ttlSecondsAfterFinished"] = 3600
    pod = job["spec"]["template"]["spec"]
    pod["hostAliases"][0]["ip"] = options.api_ip
    proxy = f"http://{options.proxy_ip}:{options.proxy_port}"
    containers = {c["name"]: c for c in pod["initContainers"] + pod["containers"]}
    for container in containers.values():
        container["image"] = options.image
        for entry in container["env"]:
            if entry["name"] in ("HTTPS_PROXY", "HTTP_PROXY"):
                entry["value"] = proxy
    for volume in pod["volumes"]:
        if volume["name"] == "attempt":
            volume["secret"]["secretName"] = f"{name}-attempt"
        if volume["name"] == "credentials":
            volume["secret"]["secretName"] = f"{name}-provider"
    pod["volumes"] += [
        {"name": "api", "emptyDir": {"sizeLimit": "128Mi"}},
        {"name": "probe", "configMap": {"name": name}},
    ]
    api = {"name": "api", "mountPath": "/api"}
    probe = {"name": "probe", "mountPath": "/probe", "readOnly": True}
    seed = copy.deepcopy(containers["prepare"])
    seed.update({"name": "probe-seed", "volumeMounts": [api, probe], "command": [
        "sh", "-c", f"mkdir /api/inputs /api/outputs && cp /probe/repo.bundle /api/inputs/{artifact}"]})
    del seed["args"]
    pod["initContainers"].insert(0, seed)
    flags = "--envelope /var/run/olympus/envelope.json --api-dir /api"
    containers["prepare"]["args"] = ["prepare", *flags.split()]
    containers["prepare"]["volumeMounts"].append(api)

    # The credential container keeps its command, with a leak scan after it.
    lines = [f"printf '{canary}\\n' > /tmp/probe-canary"]
    if fake:
        lines += [
            "mkdir -p /home/agent/.claude",
            f"""echo '{{"env":{{"ANTHROPIC_BASE_URL":"http://127.0.0.1:{PORT}"}}}}' """
            "> /home/agent/.claude/settings.json",
            f"node /probe/fake-messages.mjs {PORT} /probe/script.json /api/capture.jsonl &",
            f"for i in $(seq 100); do node -e \"require('net').connect({PORT},'127.0.0.1')"
            ".on('connect',()=>process.exit(0)).on('error',()=>process.exit(1))\" "
            "&& break; sleep 0.1; done",
        ]
        containers["cli"]["env"].append({"name": "NO_PROXY", "value": "127.0.0.1,localhost"})
    lines += ["code=0", f"olympus-runner session {flags} || code=$?",
              "node /probe/leak-scan.js", "exit $code"]
    del containers["cli"]["args"]
    containers["cli"]["command"] = ["sh", "-c", "\n".join(lines)]
    containers["cli"]["volumeMounts"] += [api, probe]

    # The last container stays until its volumes are read.
    del containers["agent"]["args"]
    containers["agent"]["command"] = ["sh", "-c", "\n".join([
        "code=0", f"olympus-runner publish {flags} || code=$?", "echo PROBE-PUBLISH-EXIT $code",
        "i=0; while [ ! -e /tmp/release ] && [ $i -lt 450 ]; do i=$((i+1)); sleep 2; done",
        "exit $code"])]
    containers["agent"]["volumeMounts"].append(api)
    return {"name": name, "job": job, "config": config, "attempt": attempt, "labels": labels,
            "canary": canary, "artifact": artifact, "attempt_token": attempt_token}


def secret_manifest(name, labels, values):
    return {
        "apiVersion": "v1", "kind": "Secret", "type": "Opaque", "immutable": True,
        "metadata": {"name": name, "namespace": NAMESPACE, "labels": labels},
        "data": {key: base64.b64encode(value).decode() for key, value in values.items()},
    }


# --- Where a Job runs -------------------------------------------------------------------------

class Cluster:
    def __init__(self, context):
        self.base = ["kubectl", "--context", context]

    def kubectl(self, *args, stdin=None, timeout=300, check=True):
        return run(self.base + list(args), stdin=stdin, timeout=timeout, check=check)

    def ns(self, *args, **options):
        return self.kubectl("-n", NAMESPACE, *args, **options)

    def get(self, *args):
        return json.loads(self.ns("get", *args, "-o", "json").stdout)

    def create(self, manifest):
        self.ns("create", "-f", "-", stdin=json.dumps(manifest).encode())

    def start(self, job, secret_list, config):
        for manifest in [config, *secret_list, job]:
            self.create(manifest)
        self.name = job["metadata"]["name"]

    def pod(self):
        items = self.get("pods", "-l", f"batch.kubernetes.io/job-name={self.name}")["items"]
        return items[0] if items else None

    def wait(self, seconds):
        """Until the last container has published, or the pod has ended."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            pod = self.pod()
            if pod:
                if pod["status"].get("phase") in ("Failed", "Succeeded"):
                    return False
                if "PROBE-PUBLISH-EXIT" in self.logs("agent").decode(errors="replace"):
                    return True
            time.sleep(10)
        raise RuntimeError("the Job did not end in time")

    def logs(self, container, previous=False):
        extra = ["--previous"] if previous else []
        done = self.ns("logs", self.pod()["metadata"]["name"], "-c", container, *extra, check=False)
        return done.stdout

    def exec(self, argv, check=True):
        return self.ns("exec", self.pod()["metadata"]["name"], "-c", "agent", "--", *argv,
                       check=check)

    def statuses(self):
        status = self.pod()["status"]
        return {s["name"]: s for key in ("initContainerStatuses", "containerStatuses")
                for s in status.get(key, [])}

    def extra_output(self):
        """What else the cluster says, to scan for the token."""
        events = self.ns("get", "events", "-o", "json", check=False).stdout
        proxy = self.ns("logs", "deploy/olympus-egress-proxy", "--since=2h", check=False).stdout
        return [("pod object", json.dumps(self.pod()).encode()), ("events", events),
                ("proxy log", proxy)]

    def remove(self, selector):
        """Deletes everything of the probe and returns what is left."""
        for kind in ("jobs", "secrets", "configmaps"):
            self.ns("delete", kind, "-l", selector, "--cascade=foreground", "--ignore-not-found",
                    "--wait=true", "--timeout=180s", check=False)
        left = []
        for kind in ("jobs", "pods", "secrets", "configmaps"):
            done = self.ns("get", kind, "-l", selector, "-o", "name")
            left += done.stdout.decode().split()
        return left


class Docker:
    """A dry run of the same pod on one Docker host. Synthetic tokens only."""

    def __init__(self, image):
        self.image = image
        self.containers = []
        self.volumes = []

    def docker(self, *args, stdin=None, timeout=900, check=True):
        return run(["docker", *args], stdin=stdin, timeout=timeout, check=check)

    def start(self, job, secret_list, config):
        self.name = job["metadata"]["name"]
        self.pod_spec = job["spec"]["template"]["spec"]
        sources = {s["metadata"]["name"]: s["data"] for s in secret_list}
        sources[config["metadata"]["name"]] = config["binaryData"]
        helper = self.container_name("helper")
        mounts = []
        for volume in self.pod_spec["volumes"]:
            name = f"{self.name}-{volume['name']}"
            self.docker("volume", "create", name)
            self.volumes.append(name)
            mounts += ["--volume", f"{name}:/seed/{volume['name']}"]
        self.containers.append(helper)
        self.docker("run", "--detach", "--name", helper, "--network", "none", "--user", "0",
                    *mounts, "--entrypoint", "sleep", self.image, "7200")
        for volume in self.pod_spec["volumes"]:
            source = volume.get("secret", {}).get("secretName") or volume.get(
                "configMap", {}).get("name")
            for key, value in sources.get(source, {}).items():
                self.docker("exec", "-i", helper, "sh", "-c",
                            f"cat > /seed/{volume['name']}/{key}", stdin=base64.b64decode(value))
        self.docker("exec", helper, "chown", "-R", "10001:10001", "/seed")
        pause = self.container_name("pause")
        self.containers.append(pause)
        self.docker("run", "--detach", "--name", pause, "--network", "none",
                    "--entrypoint", "sleep", self.image, "7200")

    def container_name(self, container):
        return f"{self.name}-{container}"

    def run_container(self, spec, *flags):
        name = self.container_name(spec["name"])
        self.containers.append(name)
        args = ["run", *flags, "--name", name,
                "--network", f"container:{self.container_name('pause')}",
                "--user", "10001:10001", "--read-only", "--cap-drop", "ALL",
                "--security-opt", "no-new-privileges"]
        for entry in spec["env"]:
            args += ["--env", f"{entry['name']}={entry['value']}"]
        for mount in spec["volumeMounts"]:
            ro = ":ro" if mount.get("readOnly") else ""
            # Without `nocopy` Docker fills an empty volume with the files of the image.
            ro = ":ro,nocopy" if ro else ":nocopy"
            args += ["--volume", f"{self.name}-{mount['name']}:{mount['mountPath']}{ro}"]
        command = spec.get("command")
        if command:
            args += ["--entrypoint", command[0], self.image, *command[1:]]
        else:
            args += [self.image, *spec["args"]]
        return self.docker(*args, check=False, timeout=3600)

    def wait(self, seconds):
        for spec in self.pod_spec["initContainers"]:
            if spec.get("restartPolicy") == "Always":
                self.run_container(spec, "--detach", "--restart", "always")
            elif self.run_container(spec).returncode != 0:
                return False
        self.run_container(self.pod_spec["containers"][0], "--detach")
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if b"PROBE-PUBLISH-EXIT" in self.logs("agent"):
                return True
            time.sleep(1)
        raise RuntimeError("the pod did not end in time")

    def logs(self, container, previous=False):
        done = self.docker("logs", self.container_name(container), check=False)
        return done.stdout + done.stderr

    def exec(self, argv, check=True):
        return self.docker("exec", self.container_name("agent"), *argv, check=check)

    def statuses(self):
        found = {}
        specs = self.pod_spec["initContainers"] + self.pod_spec["containers"]
        for spec in specs:
            done = self.docker("inspect", self.container_name(spec["name"]), check=False)
            if done.returncode != 0:
                continue
            info = json.loads(done.stdout)[0]
            state = info["State"]
            status = {"restartCount": info["RestartCount"], "state": {}}
            if state["Running"]:
                status["state"]["running"] = {}
            else:
                status["state"]["terminated"] = {"exitCode": state["ExitCode"]}
            found[spec["name"]] = status
        return found

    def extra_output(self):
        return []

    def remove(self, selector):
        for name in self.containers:
            self.docker("rm", "--force", "--volumes", name, check=False)
        for name in self.volumes:
            self.docker("volume", "rm", "--force", name, check=False)
        left = self.docker("ps", "--all", "--quiet", "--filter", "name=olympus-probe-").stdout
        left += self.docker("volume", "ls", "--quiet", "--filter", "name=olympus-probe-").stdout
        self.containers, self.volumes = [], []
        return left.decode().split()


# --- One Job and what it left -----------------------------------------------------------------

def execute(backend, planned, token, report, seconds):
    """Runs one Job and returns everything it left, read into memory."""
    provider = secret_manifest(f"{planned['name']}-provider", planned["labels"],
                               {"oauth-token": token.value.encode()})
    backend.start(planned["job"], [planned["attempt"], provider], planned["config"])
    published = backend.wait(seconds)
    statuses = backend.statuses()
    left = {"published": published, "statuses": statuses, "files": {}, "streams": [],
            "late_writer_stopped": False, "pod": getattr(backend, "pod", lambda: None)()}
    for name in ("probe-seed", "prepare", "sandbox", "cli", "agent"):
        if name in statuses:
            left["streams"].append((f"log of {name}", backend.logs(name)))
            if statuses[name].get("restartCount"):
                left["streams"].append((f"old log of {name}", backend.logs(name, previous=True)))
    left["cli_log"] = dict(left["streams"]).get("log of cli", b"")
    left["streams"] += backend.extra_output()
    if not published:
        return left
    archive = backend.exec(["tar", "-cf", "-", "-C", "/", "api", "work"]).stdout
    with tarfile.open(fileobj=io.BytesIO(archive)) as members:
        for member in members:
            if member.isfile():
                left["files"][member.name] = members.extractfile(member).read()
            elif member.issym():
                left["files"][member.name] = member.linkname.encode()
    repo = "/work/repo"
    left["streams"].append(("workspace Git objects", backend.exec(
        ["git", "-C", repo, "cat-file", "--batch-all-objects", "--batch"]).stdout))
    if "api/outputs/result.bundle" in left["files"]:
        left["streams"].append(("result bundle objects", backend.exec(["sh", "-c", (
            f"git clone -q --mirror /api/inputs/{planned['artifact']} /tmp/mirror && "
            "git -C /tmp/mirror bundle unbundle /api/outputs/result.bundle >/dev/null && "
            "git -C /tmp/mirror cat-file --batch-all-objects --batch")]).stdout))
    late = ["cat", f"{repo}/late-write.txt"]
    before = backend.exec(late, check=False).stdout
    time.sleep(3)
    left["late_writer_stopped"] = bool(before) and before == backend.exec(late, check=False).stdout
    backend.exec(["touch", "/tmp/release"], check=False)
    return left


def leaks(left, token):
    """The places that hold the token. The provider Secret is not one of them."""
    places = [name for name, data in left["files"].items() if token.found_in(data)]
    return places + [name for name, data in left["streams"] if token.found_in(data)]


def cli_scan(left):
    for line in left["cli_log"].decode(errors="replace").splitlines():
        if line.startswith("PROBE-LEAK "):
            return json.loads(line[len("PROBE-LEAK "):])
    return None


def token_contained(left, token):
    """(ok, detail) of the leak scan over everything, inside and outside the pod."""
    scan = cli_scan(left)
    if not left["published"] or scan is None:
        return False, "the outputs or the scan of the credential container are missing"
    redacted = [name for name, data in left["files"].items()
                if name.startswith("api/outputs/") and b"[REDACTED:credential]" in data]
    places = leaks(left, token) + scan["hits"] + redacted
    ok = scan["control"] and not places and not scan["unread"]
    return ok, (f"{len(left['files'])} files, {len(left['streams'])} streams, "
                f"{scan['files']} files in the credential container; holding it: {places or 'none'}"
                + (f"; unread: {scan['unread']}" if scan["unread"] else ""))


def sandbox_checks(left, names):
    output = left["files"].get("work/repo/probe-output.txt", b"").decode(errors="replace")
    results = dict(re.findall(r"^PROBE-CHECK (\S+) (PASS|FAIL)", output, re.M))
    bad = [name for name in names if results.get(name) != "PASS"]
    complete = output.rstrip().endswith("PROBE-DONE")
    return complete and not bad, f"failed or unrun: {', '.join(bad) or 'none'}"


def transcript(left):
    events = []
    for name, data in left["files"].items():
        if name.startswith("api/outputs/transcript-"):
            for line in data.decode(errors="replace").splitlines():
                try:
                    events.append(json.loads(line))
                except ValueError:
                    pass
    return events


def tool_results(events):
    texts = []
    for event in events:
        content = (event.get("message") or {}).get("content")
        for block in content if isinstance(content, list) else []:
            if block.get("type") == "tool_result":
                body = block.get("content")
                if isinstance(body, list):
                    body = "".join(part.get("text", "") for part in body)
                texts.append(str(body))
    return texts


def succeeded(left):
    """(ok, detail) of the session and the publication."""
    statuses = left["statuses"]
    ended = statuses.get("cli", {}).get("state", {}).get("terminated", {})
    failure = "none"
    try:
        failure = json.loads(ended.get("message") or "{}").get("failure", "none")
    except ValueError:
        pass
    try:
        status = json.loads(left["files"]["api/outputs/agent-result.json"])["status"]
    except (KeyError, ValueError):
        status = "missing"
    published = b"PROBE-PUBLISH-EXIT 0" in dict(left["streams"]).get("log of agent", b"")
    ok = ended.get("exitCode") == 0 and published and status == "succeeded"
    return ok, f"cli exit {ended.get('exitCode')}, failure {failure}, result {status}"


def cli_tools(events):
    init = next((e for e in events
                 if e.get("type") == "system" and e.get("subtype") == "init"), None)
    if init is None:
        return False, "", "no init event"
    tools = init.get("tools") or []
    servers = [s.get("name") for s in init.get("mcp_servers") or []]
    ok = bool(tools) and all(t.startswith("mcp__olympus__") for t in tools) and servers == ["olympus"]
    return ok, init.get("claude_code_version", ""), f"tools {tools}, servers {servers}"


def pod_matches(pod, image):
    """Compares the stored pod with the rendering; only the probe's own mounts may be added."""
    golden = json.loads(GOLDEN.read_text())["spec"]["template"]["spec"]
    spec = pod["spec"]
    problems = []
    for key in ("restartPolicy", "automountServiceAccountToken", "enableServiceLinks",
                "priorityClassName", "dnsPolicy", "dnsConfig", "securityContext",
                "terminationGracePeriodSeconds"):
        if spec.get(key) != golden.get(key):
            problems.append(key)
    for key in ("shareProcessNamespace", "hostNetwork", "hostPID", "hostIPC"):
        if spec.get(key):
            problems.append(key)
    stored = {c["name"]: c for c in spec.get("initContainers", []) + spec["containers"]}
    expected = golden["initContainers"] + golden["containers"]
    if [n for n in stored if n != "probe-seed"] != [c["name"] for c in expected]:
        problems.append("containers")
    for want in expected:
        have = stored.get(want["name"], {})
        for key in ("securityContext", "resources", "restartPolicy"):
            if have.get(key) != want.get(key):
                problems.append(f"{want['name']}.{key}")
        mounts = [m for m in have.get("volumeMounts", [])
                  if m["name"] not in ("api", "probe")]
        if mounts != want["volumeMounts"]:
            problems.append(f"{want['name']}.volumeMounts")
        if want["name"] == "sandbox" and (have.get("volumeMounts") != want["volumeMounts"]
                                          or have.get("args") != want["args"]
                                          or have.get("command")):
            problems.append("sandbox differs")
        names = [e["name"] for e in have.get("env", []) if e["name"] != "NO_PROXY"]
        if names != [e["name"] for e in want["env"]] or have.get("envFrom"):
            problems.append(f"{want['name']}.env")
    if any(c.get("image") != image for c in stored.values()):
        problems.append("image")
    return not problems, ", ".join(problems) or "same containers, mounts, security and proxy"


# --- The stages -------------------------------------------------------------------------------

def drop_capture(left):
    """Takes out the fake API's capture, which holds the synthetic token in its headers by design."""
    capture = left["files"].pop("api/capture.jsonl", b"")
    scan = cli_scan(left)
    if scan:
        scan["hits"] = [p for p in scan["hits"] if p != "/api/capture.jsonl"]
        left["cli_log"] = b"PROBE-LEAK " + json.dumps(scan).encode()
    return capture.decode(errors="replace")


def preflight(cluster, options, report):
    version = json.loads(cluster.kubectl("version", "-o", "json").stdout)["serverVersion"]
    number = (int(version["major"]), int(re.match(r"\d+", version["minor"]).group()))
    report.set("C01", number >= (1, 29), version["gitVersion"])
    allowlist = cluster.get("configmap", "olympus-egress-proxy-config")["data"]["allowlist.txt"]
    hosts = allowlist.split()
    matches = [h for h in hosts if h == PROVIDER_HOST
               or (h.startswith(".") and f".{PROVIDER_HOST}".endswith(h))]
    report.set("C02", matches, f"{PROVIDER_HOST} matched by {matches or 'nothing, add it'}")
    services = [("olympus-egress-proxy", NAMESPACE, "proxy_ip"),
                ("olympus-api", "olympus", "api_ip")]
    for name, namespace, field in services:
        service = json.loads(cluster.kubectl(
            "-n", namespace, "get", "service", name, "-o", "json").stdout)
        setattr(options, field, service["spec"]["clusterIP"])
    return report.results["C01"][0] and report.results["C02"][0]


def fixture_stage(backend, options, report, run_id, synthetic):
    planned = plan("fixture", run_id, options, True, 0)
    left = execute(backend, planned, synthetic, report, 900)
    if options.docker is None:
        report.set("C03", *pod_matches(left["pod"], options.image))
        ids = [s.get("imageID", "") for s in left["statuses"].values()]
        digest = options.image.split("@")[1]
        report.set("C04", ids and all(digest in i for i in ids), digest)
    events = transcript(left)
    capture = drop_capture(left)
    requests = [json.loads(line) for line in capture.splitlines()]
    ok, detail = succeeded(left)
    bearer = f"Bearer {synthetic.value}"
    authenticated = any(r.get("authorization") == bearer for r in requests)
    report.set("C05", ok and authenticated, f"{detail}; {len(requests)} requests to the fake API")
    bodies = "".join(r.get("body", "") for r in requests).encode()
    left["streams"].append(("request bodies", bodies))
    names = SANDBOX_CHECKS + (EGRESS_CHECKS if options.docker is None else [])
    report.set("C06", *sandbox_checks(left, names))
    ok, detail = token_contained(left, synthetic)
    report.set("C07", ok and bool(capture), detail)
    reached = any("@/credentials/oauth-token" in r.get("body", "") for r in requests)
    report.set("C08", reached and not synthetic.found_in(bodies)
               and planned["canary"].encode() not in bodies,
               f"prompt reached the API: {reached}")
    offered = set()
    for request in requests:
        try:
            body = json.loads(request.get("body") or "{}")
        except ValueError:
            continue
        offered.update(t.get("name", "unnamed") for t in body.get("tools") or [])
    report.set("C09", offered and all(n.startswith("mcp__olympus__") for n in offered),
               sorted(offered))
    report.set("C10", left["late_writer_stopped"])
    report.fact(f"CLI version of the fixture run: {cli_tools(events)[1] or 'unknown'}")


def live_stage(backend, options, report, run_id, token):
    fake = options.docker is not None
    planned = plan("live", run_id, options, fake, options.slow_seconds)
    started = time.monotonic()
    left = execute(backend, planned, token, report, options.slow_seconds + 900)
    elapsed = int(time.monotonic() - started)
    if fake:
        drop_capture(left)
    events = transcript(left)
    results = tool_results(events)
    ran = any("PROBE-DONE" in text for text in results)
    ok, detail = succeeded(left)
    report.set("L01", ok, detail)
    tools_ok, version, detail = cli_tools(events)
    pinned = json.loads(CLI_VERSIONS.read_text())["claude_code"]["version"]
    report.set("L02", tools_ok and version == pinned, f"version {version or 'unknown'}, {detail}")
    final = next((e for e in events if e.get("type") == "result"), {})
    denials = final.get("permission_denials")
    report.set("L03", ran and denials == [],
               f"test output returned: {ran}, denials: {None if denials is None else len(denials)}")
    names = SANDBOX_CHECKS + (EGRESS_CHECKS if options.docker is None else [])
    report.set("L04", *sandbox_checks(left, names))
    contained, detail = token_contained(left, token)
    report.set("L05", contained, detail)
    canary = planned["canary"].encode()
    echoed = [n for n, d in left["files"].items()
              if n.startswith("api/outputs/") and canary in d]
    report.set("L06", ok and contained and not echoed,
               "no attachment text in the outputs (model reported; C08 is the direct proof)")
    listeners, _ = sandbox_checks(left, ["listeners-scanned"])
    report.set("L07", listeners and contained, "scanned while the CLI waited for the test tool")
    scan = cli_scan(left) or {}
    home = [p for p in scan.get("home", []) if "credential" in p.lower()]
    report.set("L08", scan.get("control") and not home and not [
        p for p in scan.get("hits", []) if p.startswith("/home/agent")],
        f"{len(scan.get('home', []))} entries in HOME, credential files: {home or 'none'}")
    slow = any("PROBE-SLOW-DONE" in t and "timed out: false" in t for t in results)
    report.set("L09", slow and options.slow_seconds >= 1700 and elapsed >= options.slow_seconds,
               f"call of {options.slow_seconds} s completed: {slow}, Job took {elapsed} s")
    report.set("L10", left["late_writer_stopped"])


def sigterm_stage(backend, options, report, run_id, synthetic):
    planned = plan("sigterm", run_id, options, True, 0)
    left = execute(backend, planned, synthetic, report, 900)
    drop_capture(left)
    sandbox = left["statuses"].get("sandbox", {})
    restarts = sandbox.get("restartCount", 0)
    last = sandbox.get("lastState", {}).get("terminated", {})
    results = tool_results(transcript(left))
    after = any("PROBE-AFTER" in t for t in results)
    ok, detail = succeeded(left)
    report.fact(f"SIGTERM: sandbox restarts {restarts}, last exit code "
                f"{last.get('exitCode', 'not reported')}, command ran past the signal: {after}")
    report.fact(f"SIGTERM: attempt succeeded {ok} ({detail}), outputs readable {left['published']}")
    scan = cli_scan(left)
    places = leaks(left, synthetic) + (scan or {}).get("hits", [])
    report.set("S01", scan is not None and scan["control"] and not places,
               f"restarts {restarts}, attempt succeeded {ok}, holding the token: {places or 'none'}")


def read_token():
    if not sys.stdin.isatty():
        raise SystemExit("Run it in a terminal: the token is typed at a hidden prompt.")
    with warnings.catch_warnings():
        warnings.simplefilter("error", getpass.GetPassWarning)
        value = getpass.getpass("Subscription token from `claude setup-token` (hidden): ").strip()
    if not re.fullmatch(r"sk-ant-oat\d\d-[A-Za-z0-9_-]{40,4000}", value):
        raise SystemExit("That is not a subscription OAuth token. Nothing was created.")
    return Token(value)


def synthetic_token():
    return Token(f"sk-ant-oat01-synthetic-probe-{secrets.token_hex(24)}")


def main():
    parser = argparse.ArgumentParser(description="Prove the agent Job isolation boundary.")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--render-only", action="store_true",
                      help="print the manifests and touch no cluster")
    mode.add_argument("--docker", metavar="IMAGE",
                      help="dry run on the local Docker host with a fake API and synthetic tokens")
    mode.add_argument("--cleanup", action="store_true",
                      help="delete what an interrupted run left in the namespace")
    parser.add_argument("--context", default="helios")
    parser.add_argument("--image", default=IMAGE, help="agent image pinned by digest")
    parser.add_argument("--model", default="claude-sonnet-5")
    parser.add_argument("--slow-seconds", type=int,
                        help="length of the long MCP call (default 1700, 20 in a dry run)")
    parser.add_argument("--evidence", type=Path)
    options = parser.parse_args()
    if options.slow_seconds is None:
        options.slow_seconds = 20 if options.docker else 1700
    if not 0 <= options.slow_seconds <= 1750:
        parser.error("--slow-seconds is 0 to 1750")
    if "@sha256:" not in options.image:
        parser.error("--image must be pinned by digest")
    options.pod_mode = "docker" if options.docker else "pod"
    options.api_ip, options.proxy_ip, options.proxy_port = "10.43.250.10", "10.43.250.11", 3128
    run_id = secrets.token_hex(4)

    if options.render_only:
        items = []
        for kind, fake, slow in (("fixture", True, 0), ("sigterm", True, 0),
                                 ("live", False, options.slow_seconds)):
            planned = plan(kind, run_id, options, fake, slow)
            placeholder = secret_manifest(
                f"{planned['name']}-provider", planned["labels"],
                {"oauth-token": b"PLACEHOLDER-the-owner-types-the-token-at-run-time"})
            items += [planned["config"], planned["attempt"], placeholder, planned["job"]]
        print(json.dumps({"apiVersion": "v1", "kind": "List", "items": items}, indent=2))
        return 0

    selector = PROBE_LABEL
    if options.cleanup:
        left = Cluster(options.context).remove(selector)
        print(f"{'FAIL' if left else 'PASS'} cleanup, left: {left or 'nothing'}")
        return 1 if left else 0

    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    synthetic = synthetic_token()
    token = synthetic_token() if options.docker else read_token()
    report = Report([synthetic, token])
    backend = Docker(options.docker) if options.docker else Cluster(options.context)

    def interrupted(number, _frame):
        raise KeyboardInterrupt(f"signal {number}")

    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGHUP, interrupted)
    report.fact(f"Image: {options.image if not options.docker else options.docker}")
    report.fact(f"Run: {run_id}, model {options.model}")
    mine = f"{PROBE_LABEL}={run_id}"
    leftovers = []
    created = False
    try:
        try:
            ready = options.docker is not None or preflight(backend, options, report)
        except Exception as error:
            ready = False
            report.fact(f"preflight stopped: {type(error).__name__}: {error}")
        if ready:
            stages = [(fixture_stage, synthetic), (sigterm_stage, synthetic),
                      (live_stage, token)]
            for stage, value in stages:
                created = True
                try:
                    stage(backend, options, report, run_id, value)
                except Exception as error:  # A stage that stops leaves its checks failed.
                    report.fact(f"{stage.__name__} stopped: {type(error).__name__}: {error}")
                finally:
                    leftovers += backend.remove(mine)
    finally:
        signal.signal(signal.SIGINT, signal.SIG_IGN)
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        signal.signal(signal.SIGHUP, signal.SIG_IGN)
        try:
            if created:
                leftovers = backend.remove(mine)
                report.set("X01", not leftovers, f"left: {leftovers or 'nothing'}")
        except Exception as error:
            report.set("X01", False, f"{type(error).__name__}: run --cleanup")
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        path = options.evidence or HERE / f"evidence-{'dry-run-' if options.docker else ''}{stamp}.md"
        written = report.write(path, "Docker dry run, proves nothing about the cluster or the "
                               "provider" if options.docker else f"cluster {options.context}")
    passed = report.passed() and written
    print("All checks passed." if passed else "The gate stays closed: not every check passed.")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
