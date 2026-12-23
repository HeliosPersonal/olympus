import { test } from "node:test";
import assert from "node:assert/strict";

// AC-15 run graph model and client ETag handling (rust-core T15).

const jsonResponse = (status, body, headers = {}) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", ...headers },
  });

const def = (key, kind, role = null) => ({ key, kind, title: key, role });
const next = (from, to) => ({ from, to, kind: "next", max_iterations: null });

// The default workflow graph, as the API publishes it (config dropped).
const GRAPH = {
  schema_version: 1,
  nodes: [
    def("context", "agent", "explorer"),
    def("analysis", "agent", "analyst"),
    def("developer", "agent", "developer"),
    def("qa", "agent", "qa"),
    def("join_dev_qa", "join"),
    def("oracle_review", "agent", "oracle"),
    def("oracle_gate", "gate"),
    def("ci", "operation"),
    def("approval", "human"),
    def("deploy", "operation"),
  ],
  edges: [
    next("context", "analysis"),
    next("analysis", "developer"),
    next("analysis", "qa"),
    next("developer", "join_dev_qa"),
    next("qa", "join_dev_qa"),
    next("join_dev_qa", "oracle_review"),
    next("oracle_review", "oracle_gate"),
    next("oracle_gate", "ci"),
    next("ci", "approval"),
    next("approval", "deploy"),
    { from: "oracle_gate", to: "developer", kind: "rework", max_iterations: 3 },
  ],
};

const LAYERS = [
  ["context"],
  ["analysis"],
  ["developer", "qa"],
  ["join_dev_qa"],
  ["oracle_review"],
  ["oracle_gate"],
  ["ci"],
  ["approval"],
  ["deploy"],
];

const nodeState = (key, state, extra = {}) => ({
  node_key: key,
  state,
  iteration: 0,
  attempt_count: 0,
  is_active: false,
  iterations: [],
  rework: null,
  join: null,
  ...extra,
});

async function modules() {
  const client = await import("../src/api/client.ts");
  const graph = await import("../src/api/graph.ts");
  return { client, graph };
}

test("layout_layers_default_graph", async () => {
  const { graph } = await modules();
  const { layers, positions } = graph.layout(GRAPH);
  assert.deepEqual(layers, LAYERS);
  assert.deepEqual(positions.developer, { layer: 2, row: 0 });
  assert.deepEqual(positions.qa, { layer: 2, row: 1 });
  assert.deepEqual(positions.deploy, { layer: 8, row: 0 });
});

test("layout_ignores_rework_edges", async () => {
  const { graph } = await modules();
  const withoutRework = { ...GRAPH, edges: GRAPH.edges.filter((e) => e.kind !== "rework") };
  assert.deepEqual(graph.layout(withoutRework).layers, LAYERS);
  assert.deepEqual(graph.layout(GRAPH).layers, LAYERS);
});

test("neighbor_follows_edges", async () => {
  const { graph } = await modules();
  const cases = [
    ["context", "next", "analysis"],
    ["analysis", "next", "developer"],
    ["developer", "next", "join_dev_qa"],
    ["developer", "prev", "analysis"],
    ["join_dev_qa", "prev", "developer"],
    ["context", "prev", null],
    ["deploy", "next", null],
    ["developer", "down", "qa"],
    ["qa", "up", "developer"],
    ["developer", "up", null],
    ["qa", "down", null],
    ["developer", "first", "context"],
    ["developer", "last", "deploy"],
  ];
  for (const [key, move, expected] of cases) {
    assert.equal(graph.neighbor(GRAPH, key, move), expected, `${key} ${move}`);
  }
});

test("node_accessible_name", async () => {
  const { graph } = await modules();
  const developer = GRAPH.nodes.find((n) => n.key === "developer");
  const running = nodeState("developer", "running", {
    iteration: 1,
    attempt_count: 2,
    is_active: true,
    iterations: [
      { iteration: 0, step_id: "s0", status: "succeeded" },
      { iteration: 1, step_id: "s1", status: "claimed" },
    ],
    rework: { max_iterations: 3, used: 1 },
  });
  assert.equal(
    graph.accessibleName(running, developer),
    "developer, agent, Running, iteration 2 of 4",
  );
  const past = { ...running, iteration: 4, rework: { max_iterations: 3, used: 4 } };
  assert.equal(graph.accessibleName(past, developer), "developer, agent, Running, iteration 5");
  const context = GRAPH.nodes.find((n) => n.key === "context");
  assert.equal(
    graph.accessibleName(nodeState("context", "succeeded"), context),
    "context, agent, Succeeded",
  );
});

test("announcement_on_state_change", async () => {
  const { graph } = await modules();
  const running = nodeState("developer", "running");
  const succeeded = nodeState("developer", "succeeded");
  assert.equal(
    graph.announcement(running, succeeded, "developer"),
    "developer is now Succeeded",
  );
  assert.equal(graph.announcement(undefined, succeeded, "developer"), null);
  assert.equal(graph.announcement(succeeded, succeeded, "developer"), null);
});

test("format_cost", async () => {
  const { graph } = await modules();
  assert.equal(graph.formatCost(0), "$0.00");
  assert.equal(graph.formatCost(1234567), "$1.23");
  assert.equal(graph.formatCost(null), "Usage not recorded yet");
});

// AC-09 labelled usage (agent-delivery T9).
const usage = (changes = {}) => ({
  input_tokens: 12345,
  output_tokens: 3210,
  api_equivalent_usd_micros: 1234567,
  allocated_share_usd_micros: 400000,
  incomplete_attempts: 0,
  unpriced_attempts: 0,
  unshared_attempts: 0,
  pricing_revisions: [1],
  ...changes,
});

const TOKENS = "Provider-reported tokens 12,345 in / 3,210 out";
const ESTIMATE = "API-equivalent estimate $1.23";
const SHARE = "Allocated subscription share $0.40";
const TOKENS_AT_LEAST = "Provider-reported tokens at least 12,345 in / 3,210 out";
const ESTIMATE_AT_LEAST = "API-equivalent estimate at least $1.23";
const SHARE_AT_LEAST = "Allocated subscription share at least $0.40";

test("format_tokens", async () => {
  const { graph } = await modules();
  const cases = [
    [0, "0"],
    [999, "999"],
    [12345, "12,345"],
    [1234567, "1,234,567"],
  ];
  for (const [count, expected] of cases) {
    assert.equal(graph.formatTokens(count), expected);
  }
});

test("describe_usage", async () => {
  const { graph } = await modules();
  const cases = [
    [usage(), [TOKENS, ESTIMATE, SHARE]],
    [
      usage({ incomplete_attempts: 2 }),
      [TOKENS_AT_LEAST, ESTIMATE_AT_LEAST, SHARE, "2 attempts without complete usage"],
    ],
    [
      usage({ unpriced_attempts: 3 }),
      [TOKENS, ESTIMATE_AT_LEAST, SHARE, "3 attempts without a price"],
    ],
    [usage({ unshared_attempts: 2 }), [TOKENS, ESTIMATE, SHARE_AT_LEAST]],
    [
      usage({ incomplete_attempts: 4, unpriced_attempts: 3, unshared_attempts: 2 }),
      [
        TOKENS_AT_LEAST,
        ESTIMATE_AT_LEAST,
        SHARE_AT_LEAST,
        "4 attempts without complete usage",
        "3 attempts without a price",
      ],
    ],
    // An unknown sum has no line: nothing is shown as zero.
    [usage({ input_tokens: null, output_tokens: null }), [ESTIMATE, SHARE]],
    [usage({ api_equivalent_usd_micros: null }), [TOKENS, SHARE]],
    [usage({ allocated_share_usd_micros: null }), [TOKENS, ESTIMATE]],
    [
      usage({
        input_tokens: null,
        output_tokens: null,
        api_equivalent_usd_micros: null,
        allocated_share_usd_micros: null,
        incomplete_attempts: 2,
        pricing_revisions: [],
      }),
      ["2 attempts without complete usage"],
    ],
    [null, []],
    [undefined, []],
  ];
  for (const [breakdown, expected] of cases) {
    assert.deepEqual(graph.describeUsage(breakdown), expected, JSON.stringify(breakdown));
  }
  // The lines follow the language of the portal.
  const ukrainian = graph.describeUsage(usage(), (_, uk) => uk);
  assert.equal(ukrainian.length, 3);
  for (const line of ukrainian) assert.match(line, /[а-яіїєґ]/i, line);
});

test("get_run_graph_sends_etag", async () => {
  const { client } = await modules();
  const etag = 'W/"graph-abc123"';
  const calls = [];
  const fetchImpl = async (url, init = {}) => {
    calls.push({ url: String(url), init });
    if (calls.length === 1) {
      return jsonResponse(200, { run: { id: "r1" }, graph: GRAPH, nodes: [], cost: {} }, { etag });
    }
    return new Response(null, { status: 304 });
  };
  const api = client.createClient({ fetchImpl });

  const first = await api.getRunGraph("p1", "r1");
  assert.equal(first.status, 200);
  assert.equal(first.etag, etag);
  assert.deepEqual(first.body.graph, GRAPH);
  assert.ok(calls[0].url.endsWith("/api/v1/projects/p1/runs/r1/graph"), calls[0].url);
  assert.equal(new Headers(calls[0].init.headers).has("If-None-Match"), false);

  const second = await api.getRunGraph("p1", "r1", etag);
  assert.deepEqual(second, { status: 304 });
  assert.equal(new Headers(calls[1].init.headers).get("If-None-Match"), etag);
});
