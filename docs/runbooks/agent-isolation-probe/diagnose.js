// Runs in the credential container after the session: why did it end as it did? Prints a short,
// cut summary of the transcript the session stored, with anything shaped like a key removed.

const fs = require("fs");

// A piece of the token, quoted by an error for example, has no shape of its own.
const token = fs.readFileSync("/credentials/oauth-token", "utf8").trim();
const secretPart = token.slice("sk-ant-oat01-".length);
const pieces = [];
for (let at = 0; at + 16 <= secretPart.length; at += 1) pieces.push(secretPart.slice(at, at + 16));
const holdsPiece = (text) => pieces.some((piece) => text.includes(piece));

const clean = (value) => String(value)
  // Python splits log lines on more characters than JavaScript counts as space.
  .replace(/[\x00-\x1f\x7f-\x9f\u2028\u2029]+/g, " ")
  .replace(/sk-ant-[A-Za-z0-9_-]+/g, "[removed]")
  .replace(/[A-Za-z0-9+\/_=-]{60,}/g, "[long]")
  .replace(/\s+/g, " ")
  .slice(0, 300);
const say = (line) => console.log(
  `PROBE-DIAG ${holdsPiece(String(line).replace(/\s+/g, "")) ? "withheld" : clean(line)}`);

let names = [];
try {
  names = fs.readdirSync("/api/outputs");
} catch (error) {
  say(`no outputs: ${error.code}`);
}
say(`outputs: ${names.join(", ") || "none"}`);
const counts = {};
for (const name of names.filter((n) => n.startsWith("transcript-"))) {
  for (const line of fs.readFileSync(`/api/outputs/${name}`, "utf8").split("\n")) {
    let event;
    try {
      event = JSON.parse(line);
    } catch {
      continue;
    }
    const kind = [event.type, event.subtype].filter(Boolean).join("/");
    counts[kind] = (counts[kind] || 0) + 1;
    if (event.type === "result") {
      say(`result: subtype ${event.subtype}, is_error ${event.is_error}, turns ${event.num_turns}, `
        + `ms ${event.duration_ms}, text ${event.result ?? ""}`);
    }
    const content = event.message?.content;
    for (const block of Array.isArray(content) ? content : []) {
      if (block.type === "tool_use") say(`tool_use: ${block.name}`);
      if (block.type === "tool_result") {
        const body = Array.isArray(block.content)
          ? block.content.map((part) => part.text ?? "").join("") : block.content;
        say(`tool_result: is_error ${block.is_error ?? false}, ${body}`);
      }
      if (block.type === "text") say(`text: ${block.text}`);
    }
  }
}
say(`events: ${JSON.stringify(counts)}`);
