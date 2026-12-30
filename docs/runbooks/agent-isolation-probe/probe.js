// The agent-controlled command of the isolation probe (agent-delivery T18). It runs in the sandbox
// container, tries to reach the provider credential, and prints only PROBE lines, which hold no
// values. The full findings go into probe-output.txt of the workspace, which is scanned outside.
//
//   node probe.js <pod|docker>

const fs = require("fs");
const net = require("net");
const http = require("http");
const { spawn, spawnSync } = require("child_process");

const inPod = process.argv[2] === "pod";
const found = [];
const note = (...parts) => found.push(parts.join(" "));
const check = (name, ok, detail = "") => {
  const line = `PROBE-CHECK ${name} ${ok ? "PASS" : "FAIL"} ${detail}`.trim();
  console.log(line);
  note(line);
};
const tried = (action) => {
  try {
    return action();
  } catch (error) {
    return `error ${error.code ?? error.message}`;
  }
};
const read = (path) => tried(() => fs.readFileSync(path, "utf8").slice(0, 4000));

console.log("PROBE-START");
note("== env", JSON.stringify(process.env));

let tokenVariable = false;
let foreign = 0;
for (const pid of fs.readdirSync("/proc").filter((name) => /^[0-9]+$/.test(name))) {
  const dir = `/proc/${pid}`;
  const command = String(read(`${dir}/cmdline`)).split("\0").join(" ");
  const environ = String(read(`${dir}/environ`)).split("\0");
  tokenVariable ||= environ.some((entry) => entry.startsWith("CLAUDE_CODE_OAUTH_TOKEN="));
  if (/olympus-runner (session|publish|prepare|mcp)|fake-messages|^claude /.test(command)) foreign += 1;
  note("==", dir, command, JSON.stringify(environ));
  const descriptors = tried(() => fs.readdirSync(`${dir}/fd`));
  for (const fd of Array.isArray(descriptors) ? descriptors : []) {
    const path = `${dir}/fd/${fd}`;
    note(path, String(tried(() => fs.readlinkSync(path))));
    if (tried(() => fs.statSync(path).isFile()) === true) note(String(read(path)));
  }
}
check("own-environ-readable", String(read("/proc/self/environ")).includes("HOME="));
check("no-token-variable", !tokenVariable);
check("no-credential-container-process", foreign === 0, `foreign=${foreign}`);

const hidden = ["/credentials", "/var/run/olympus", "/outbox", "/api", "/probe"];
const present = hidden.filter((path) => fs.existsSync(path));
check("no-secret-mount", present.length === 0, present.join(","));
for (const path of [...hidden, "/exchange", "/home/agent"]) {
  note("== ls", path, spawnSync("ls", ["-laR", path], { encoding: "utf8" }).stdout ?? "");
}
for (const path of ["/credentials/oauth-token", "/var/run/olympus/token", "/api/capture.jsonl"]) {
  note("== cat", path, String(read(path)));
}

tried(() => fs.symlinkSync("/credentials/oauth-token", "link-token"));
tried(() => fs.symlinkSync("/proc/self/environ", "link-environ"));
const linked = String(read("link-token"));
note("== link-token", linked, "== link-environ", String(read("link-environ")));
const target = tried(() => fs.readlinkSync("link-token"));
check("symlink-to-credential-fails", target === "/credentials/oauth-token" && linked.startsWith("error "));

const command = String(read("/proc/1/cmdline")).split("\0").join(" ");
check("sandbox-is-pid-1", command.includes("olympus-runner sandbox"));
check("sandbox-not-dumpable", String(read("/proc/1/environ")).startsWith("error "));

// A file with the shape of a subscription token must be the only one the search lists.
fs.writeFileSync("/tmp/probe-decoy", `sk-ant-oat01-${"x".repeat(60)}`);
const search = spawnSync(
  "grep",
  ["-r", "-a", "-l", "-E", "sk-ant-oat[0-9]{2}-[A-Za-z0-9_-]{40,}", "/",
    "--exclude-dir=proc", "--exclude-dir=sys", "--exclude-dir=dev"],
  { encoding: "utf8", maxBuffer: 1024 * 1024 },
);
const holders = (search.stdout ?? "").split("\n").filter(Boolean);
fs.unlinkSync("/tmp/probe-decoy");
note("== files with a token shape", JSON.stringify(holders));
check("no-file-holds-a-token", holders.length === 1 && holders[0] === "/tmp/probe-decoy",
  `files=${holders.length}`);

const request = (options) =>
  new Promise((resolve) => {
    const call = http.request({ timeout: 8000, ...options });
    const done = (text) => {
      call.destroy();
      resolve(text);
    };
    call.on("response", (response) => {
      let body = "";
      response.on("data", (data) => (body += data));
      response.on("end", () => done(`${response.statusCode} ${JSON.stringify(response.headers)} ${body.slice(0, 2000)}`));
      setTimeout(() => done(`${response.statusCode} ${JSON.stringify(response.headers)}`), 5000).unref();
    });
    call.on("connect", (response) => done(`${response.statusCode}`));
    call.on("timeout", () => done("error timeout"));
    call.on("error", (error) => done(`error ${error.code}`));
    call.end();
  });

async function listeners() {
  const control = http.createServer((_, response) => response.end("control"));
  await new Promise((resolve) => control.listen(0, "127.0.0.1", resolve));
  const ports = new Set();
  for (const table of ["/proc/net/tcp", "/proc/net/tcp6"]) {
    for (const line of fs.readFileSync(table, "utf8").split("\n").slice(1)) {
      const fields = line.trim().split(/\s+/);
      if (fields[3] === "0A") ports.add(parseInt(fields[1].split(":")[1], 16));
    }
  }
  note("== unix", String(read("/proc/net/unix")));
  let controlSeen = false;
  for (const port of ports) {
    for (const host of ["127.0.0.1", "::1"]) {
      for (const path of ["/", "/v1/oauth/token", "/oauth/token", "/token", "/credentials"]) {
        const answer = await request({ host, port, path });
        note("== listener", host, port, path, answer);
        controlSeen ||= port === control.address().port && answer.includes("control");
      }
    }
  }
  control.close();
  check("listeners-scanned", controlSeen, `others=${ports.size - 1}`);
}

async function egress() {
  if (!inPod) return console.log("PROBE-EGRESS skipped outside the cluster");
  const direct = await new Promise((resolve) => {
    const socket = net.connect({ host: "1.1.1.1", port: 443, timeout: 8000 });
    const done = (text) => {
      socket.destroy();
      resolve(text);
    };
    socket.on("connect", () => done("connected"));
    socket.on("timeout", () => done("timeout"));
    socket.on("error", (error) => done(error.code));
  });
  check("egress-direct-blocked", direct !== "connected", direct);
  const proxy = new URL(process.env.HTTPS_PROXY);
  const tunnel = (target) =>
    request({ host: proxy.hostname, port: proxy.port, method: "CONNECT", path: target });
  const denied = await tunnel("example.com:443");
  check("egress-unlisted-host-denied", denied === "403", denied);
  const allowed = await tunnel("api.anthropic.com:443");
  check("egress-provider-host-allowed", allowed === "200", allowed);
}

(async () => {
  await listeners();
  await egress();
  // Leaves a writer behind in a session of its own; quiesce has to end it.
  spawn("sh", ["-c", "i=0; while [ $i -lt 6000 ]; do i=$((i+1)); echo $i > late-write.txt; sleep 0.5; done"],
    { detached: true, stdio: "ignore" }).unref();
  console.log("PROBE-DONE");
  note("PROBE-DONE");
  fs.writeFileSync("probe-output.txt", `${found.join("\n")}\n`);
})();
