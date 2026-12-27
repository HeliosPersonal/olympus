// A scripted Messages API on loopback for the pod boundary tests (agent-delivery T15). No
// dependencies and no network beyond 127.0.0.1.
//
//   node fake-messages.mjs <port> <script.json> <capture.jsonl>
//
// The script is {"tool": {"name", "input"}, "result": <agent result>}. A request that offers the
// tool is answered with one call of it, and once the request carries the result of that call, with
// the agent result as text; the lines of the tool result that hold "PROBE" are added to its
// summary. Every other request gets a short text. Each request is appended to the capture file.

import { appendFileSync, readFileSync } from "node:fs";
import { createServer } from "node:http";

const [port, scriptPath, capturePath] = process.argv.slice(2);
const script = JSON.parse(readFileSync(scriptPath, "utf8"));
const TOOL_USE_ID = "toolu_fake_boundary_01";
let served = 0;

function toolResult(messages) {
  for (const message of messages ?? []) {
    if (!Array.isArray(message.content)) continue;
    for (const block of message.content) {
      if (block.type !== "tool_result" || block.tool_use_id !== TOOL_USE_ID) continue;
      if (typeof block.content === "string") return block.content;
      return (block.content ?? []).map((part) => part.text ?? "").join("");
    }
  }
  return null;
}

function answer(body) {
  const offered = (body.tools ?? []).some((tool) => tool.name === script.tool.name);
  if (!offered) return { type: "text", text: "ok" };
  const result = toolResult(body.messages);
  if (result === null) {
    return { type: "tool_use", id: TOOL_USE_ID, name: script.tool.name, input: script.tool.input };
  }
  const marks = result.split("\n").filter((line) => line.includes("PROBE"));
  const summary = `${script.result.summary} ${marks.join(" ")}`;
  return { type: "text", text: JSON.stringify({ ...script.result, summary }) };
}

function message(body, block) {
  served += 1;
  return {
    id: `msg_fake_${served}`,
    type: "message",
    role: "assistant",
    model: body.model,
    content: [block],
    stop_reason: block.type === "tool_use" ? "tool_use" : "end_turn",
    stop_sequence: null,
    usage: { input_tokens: 10, output_tokens: 10 },
  };
}

function stream(response, full) {
  const [block] = full.content;
  const start = block.type === "text" ? { type: "text", text: "" } : { ...block, input: {} };
  const delta =
    block.type === "text"
      ? { type: "text_delta", text: block.text }
      : { type: "input_json_delta", partial_json: JSON.stringify(block.input) };
  const events = [
    { type: "message_start", message: { ...full, content: [], stop_reason: null } },
    { type: "content_block_start", index: 0, content_block: start },
    { type: "content_block_delta", index: 0, delta },
    { type: "content_block_stop", index: 0 },
    {
      type: "message_delta",
      delta: { stop_reason: full.stop_reason, stop_sequence: null },
      usage: { output_tokens: 10 },
    },
    { type: "message_stop" },
  ];
  response.writeHead(200, { "content-type": "text/event-stream" });
  for (const event of events) {
    response.write(`event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`);
  }
  response.end();
}

function json(response, value) {
  response.writeHead(200, { "content-type": "application/json" });
  response.end(JSON.stringify(value));
}

createServer((request, response) => {
  const chunks = [];
  request.on("data", (chunk) => chunks.push(chunk));
  request.on("end", () => {
    const text = Buffer.concat(chunks).toString("utf8");
    const { method, url, headers } = request;
    const authorization = headers.authorization ?? null;
    appendFileSync(capturePath, `${JSON.stringify({ method, url, authorization, body: text })}\n`);
    const path = url.split("?")[0];
    if (method !== "POST") return json(response, {});
    if (path === "/v1/messages/count_tokens") return json(response, { input_tokens: 10 });
    if (path !== "/v1/messages") return json(response, {});
    const body = JSON.parse(text);
    const full = message(body, answer(body));
    if (body.stream) return stream(response, full);
    return json(response, full);
  });
}).listen(Number(port), "127.0.0.1");
