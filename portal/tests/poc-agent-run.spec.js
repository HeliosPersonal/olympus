import { test, expect } from "@playwright/test";

// AC-10 (agent-delivery T10): a run started from the Rust run screen goes on without a browser,
// keeps its evidence over a restart of the orchestrator and of the API, and shows one rework.
// Project `agent`: the real orchestrator and API with fake agents, checks and GitHub.
const CONTROL = "http://127.0.0.1:4181";
const RUNS_URL = "**/api/v1/projects/*/runs";
// The longest wait for a state. A deferred Job or CI look alone takes 60 s.
const DEADLINE = 300000;

test.setTimeout(600000);

async function control(path, method = "GET", body) {
  const response = await fetch(`${CONTROL}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? (method === "POST" ? "{}" : undefined) : JSON.stringify(body),
    // A stop or a start of the fixture fails after 30 s by itself.
    signal: AbortSignal.timeout(60000),
  });
  const text = await response.text();
  expect(response.ok, `${method} ${path} -> ${response.status} ${text}`).toBe(true);
  return text ? JSON.parse(text) : null;
}

const report = (run) => control(`/report?run=${encodeURIComponent(run)}`);

const table = (page) => page.getByRole("table");
const stepRows = (page, node) =>
  table(page)
    .getByRole("row")
    .filter({ has: page.getByRole("cell", { name: node, exact: true }) });
const iterations = async (page, node) =>
  (await stepRows(page, node).locator("td:nth-child(3)").allTextContents()).map((t) => t.trim()).sort();

// A browser of its own, signed in as the owner on the Rust run screen with T-1 selected. `work`
// uses it; afterwards its routes are drained and it is closed.
async function inBrowser(browser, testInfo, projectId, work) {
  const { baseURL, viewport } = testInfo.project.use;
  const context = await browser.newContext({ baseURL, viewport });
  try {
    await context.addInitScript(() => localStorage.setItem("gf.locale", "en"));
    const page = await context.newPage();
    try {
      await openRustRun(page, projectId);
      await work(page);
    } finally {
      await page.unrouteAll({ behavior: "wait" });
    }
  } finally {
    await context.close();
  }
}

async function openRustRun(page, projectId) {
  const hash = `#poc/${projectId}`;
  const goToHash = () =>
    page.evaluate((h) => {
      window.location.hash = h;
    }, hash);
  const start = page.getByRole("button", { name: "Start run", exact: true });
  await page.goto("/");
  const landing = page.getByRole("button", { name: "Sign in", exact: true });
  await expect(landing.or(page.locator("aside"))).toBeVisible();
  if (await landing.isVisible()) await landing.click();
  await expect(page.locator("aside")).toBeVisible();
  await goToHash();
  const signIn = page.getByRole("link", { name: "Sign in", exact: true });
  await expect(signIn.or(start)).toBeVisible();
  if (await signIn.isVisible()) {
    await signIn.click();
    await page.waitForURL(/#poc/);
    const demo = page.getByRole("button", { name: "Sign in", exact: true });
    await expect(demo.or(start)).toBeVisible();
    if (await demo.isVisible()) await demo.click();
    await goToHash();
  }
  await expect(start).toBeVisible();
  const task = page.getByRole("button", { name: /^T-1 / });
  if ((await task.count()) > 0) await task.click();
  await expect(page.getByRole("heading", { level: 3, name: /^T-1 / })).toBeVisible();
}

const byNode = (steps) => (node) => steps.filter((step) => step.node_key === node);

test("browser_closed_agent_run_keeps_its_evidence", async ({ browser }, testInfo) => {
  await control("/identity", "POST", { subject: "owner-sub" });
  const seed = await control("/seed");
  expect(seed.source_revision).toMatch(/^[0-9a-f]{40}$/);
  // Nothing works on the run while a browser exists.
  await control("/stop-orchestrator", "POST");

  let runId;
  await inBrowser(browser, testInfo, seed.project_main, async (page) => {
    // The portal still sends its fixed fake revision; agents need the one of the mirror.
    await page.route(RUNS_URL, async (route) => {
      if (route.request().method() !== "POST") return route.fallback();
      const body = route.request().postDataJSON();
      await route.continue({ postData: JSON.stringify({ ...body, source_revision: seed.source_revision }) });
    });
    const created = page.waitForResponse(
      (r) => /\/api\/v1\/projects\/[^/]+\/runs$/.test(new URL(r.url()).pathname) && r.request().method() === "POST",
    );
    await page.getByRole("button", { name: "Start run", exact: true }).click();
    const response = await created;
    expect(response.status()).toBe(201);
    const { run } = await response.json();
    expect(run.source_revision).toBe(seed.source_revision);
    runId = run.id;
  });
  expect(browser.contexts()).toHaveLength(0);

  await control("/start-orchestrator", "POST");
  // The deferral of `ci` as the report shows it: the step is ready again, with both verdicts
  // and the pull request.
  let kept;
  await expect(async () => {
    kept = await report(runId);
    expect({
      ci: byNode(kept.steps)("ci").map((step) => step.status),
      verdicts: kept.verdicts.length,
      pull_requests: kept.pull_requests.length,
    }).toEqual({ ci: ["ready"], verdicts: 2, pull_requests: 1 });
  }).toPass({ timeout: DEADLINE, intervals: [1000] });
  expect(kept.run_id).toBe(runId);
  expect(kept.production_mutations).toBe(0);
  expect(Object.keys(kept.branches).sort()).toEqual(["developer", "qa"]);
  expect(kept.artifacts.length).toBeGreaterThan(0);

  // A restart is a new process, not an answer about the old one.
  for (const path of ["/restart-orchestrator", "/restart-api"]) {
    const { old_pid, new_pid } = await control(path, "POST");
    for (const pid of [old_pid, new_pid]) {
      expect(Number.isInteger(pid) && pid > 0, `${path} answers {old_pid, new_pid}, got ${pid}`).toBe(true);
    }
    expect(new_pid, `${path} started another process`).not.toBe(old_pid);
  }
  expect(browser.contexts()).toHaveLength(0);

  await inBrowser(browser, testInfo, seed.project_main, async (page) => {
    await expect(page.getByRole("link", { name: "Open graph", exact: true })).toHaveAttribute(
      "href",
      `#poc/${seed.project_main}/run/${runId}`,
    );
    await expect(stepRows(page, "approval").getByRole("cell", { name: "waiting", exact: true })).toBeVisible({
      timeout: DEADLINE,
    });
    for (const node of ["merge", "candidate"]) {
      await expect(stepRows(page, node).getByRole("cell", { name: "succeeded", exact: true })).toBeVisible();
    }
    await expect(stepRows(page, "deploy").getByRole("cell", { name: "pending", exact: true })).toBeVisible();

    // One rework under the same run: a second developer step, and no second QA step.
    await expect(stepRows(page, "developer")).toHaveCount(2);
    expect(await iterations(page, "developer")).toEqual(["0", "1"]);
    await expect(stepRows(page, "qa")).toHaveCount(1);
    expect(await iterations(page, "qa")).toEqual(["0"]);

    const final = await report(runId);
    expect(final.task_id).toBe(kept.task_id);
    expect(final.run_id).toBe(kept.run_id);
    expect(final.run_status).toBe("running");
    expect(final.production_mutations).toBe(0);
    for (const [name, keep] of [
      ["step", (r) => r.steps.map((s) => `${s.node_key}#${s.iteration}=${s.step_id}`)],
      ["attempt", (r) => r.attempts.map((a) => `${a.node_key}#${a.iteration}=${a.attempt_id}`)],
      ["verdict", (r) => r.verdicts.map((v) => JSON.stringify(v))],
      ["artifact", (r) => r.artifacts.map((a) => `${a.name}=${a.id}`)],
      ["pull request", (r) => r.pull_requests.map((p) => `${p.number}=${p.head_sha}`)],
    ]) {
      expect(keep(kept).length, `${name} ids kept before the restart`).toBeGreaterThan(0);
      expect(keep(final), `${name} ids after the restart`).toEqual(expect.arrayContaining(keep(kept)));
    }
    expect(final.branches).toEqual(kept.branches);
    expect(final.pull_requests).toHaveLength(1);
    expect(byNode(final.attempts)("qa").map((a) => a.outcome)).toEqual(["succeeded"]);
    expect(final.rework.map((r) => r.route)).toEqual(["developer"]);

    const panel = page.getByRole("region", { name: "Delivery evidence" });
    await expect(panel.getByRole("heading", { name: "Delivery evidence", exact: true })).toBeVisible();
    for (const role of ["developer", "qa"]) {
      const { branch, head_sha } = final.branches[role];
      await expect(panel.getByText(`Branch ${role} ${branch} ${head_sha.slice(0, 7)}`, { exact: true })).toBeVisible();
    }
    // Newest first: the pair after the rework counts, the one before it is invalidated.
    for (const [index, status] of ["current", "invalidated"].entries()) {
      const { developer_sha, qa_sha } = final.verdicts[index];
      await expect(
        panel.getByText(
          `Verified pair developer ${developer_sha.slice(0, 7)} qa ${qa_sha.slice(0, 7)} brief revision 1 pass ${status}`,
          { exact: true },
        ),
      ).toBeVisible();
    }

    await expect(page.getByRole("link", { name: "context-pack-r1.json", exact: true })).toBeVisible();
    await expect(page.getByRole("link", { name: "analyst-brief-r1.json", exact: true })).toBeVisible();
    await expect(page.getByRole("link", { name: /^verification-.*\.json$/ })).toHaveCount(2);
    await expect(page.getByRole("link", { name: /^transcript-.*\.jsonl$/ })).toHaveCount(final.attempts.length);

    // The graph counts iterations from 1.
    await page.getByRole("link", { name: "Open graph", exact: true }).click();
    const tree = page.getByRole("tree", { name: "Workflow graph" });
    await expect(tree.getByRole("treeitem", { name: /^developer, / })).toContainText("iteration 2 of");
    await expect(tree.getByRole("treeitem", { name: /^qa, / })).toContainText("iteration 1 of");

    // The evidence of the pull request and the tracker.
    console.log(
      JSON.stringify({
        task_id: final.task_id,
        run_id: final.run_id,
        attempt_ids: final.attempts.map((a) => a.attempt_id),
        evidence_artifact_ids: final.verdicts.map((v) => v.evidence_artifact_id),
        live_provider: final.live_provider,
      }),
    );
  });
});
