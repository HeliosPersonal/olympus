import { test, expect } from "@playwright/test";
import { mockCore, task } from "./core-mock.js";

// Every navigation entry of the production portal, and the words it shows (project `prototype`).
const content = (page) => page.locator(".content");
const RUN_ID = "11111111-1111-1111-1111-111111111111";
const RUN = { id: RUN_ID, status: "blocked", status_reason: "rework_limit_reached", workflow_revision: 1 };
const KEYS = [
  "context", "analysis", "developer", "qa", "join_dev_qa", "oracle_review", "oracle_gate", "ci", "approval", "deploy",
];
const GRAPH = {
  graph: {
    schema_version: 1,
    nodes: KEYS.map((key) => ({
      key,
      kind: key === "approval" ? "human" : "agent",
      title: key,
      role: key === "developer" ? "developer" : null,
      config: {},
    })),
    edges: KEYS.slice(1).map((to, i) => ({ from: KEYS[i], to, kind: "next", max_iterations: null })),
  },
  run: RUN,
  nodes: [],
};
const BLOCKED = task(2, { state: "blocked", queueable: false, latest_run: RUN, title: "Blocked work" });
const P = "/api/v1/projects/p1";
const run = `GET ${P}/runs/${RUN_ID}`;
const ROUTES = {
  [`${run}/graph`]: { json: GRAPH },
  [`${run}/attempts`]: { json: { attempts: [] } },
  [`${run}/artifacts`]: { json: { artifacts: [] } },
  [run]: { json: { run: RUN, steps: [] } },
  [`GET ${P}/events`]: {
    json: {
      events: [
        {
          id: "e1",
          time: "2026-03-01T10:00:00+00:00",
          label: "workflow.step.succeeded",
          actor: "machine:olympus-observer",
          task_id: BLOCKED.id,
          node_key: "join_dev_qa",
          from: null,
          to: null,
        },
      ],
      next_before: null,
    },
  },
};

const PAGES = [
  "overview", "board", "builder", "agents", "metrics", "env", "monitor", "audit", "projects", "cluster", "access",
  "inbox", "telegram", "poc",
];

for (const locale of ["en", "uk"]) {
  for (const width of [1440, 390]) {
    test(`every navigation entry has a heading and no page error (${locale}, ${width})`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      const errors = [];
      page.on("pageerror", (e) => errors.push(e.message));
      await page.addInitScript((value) => localStorage.setItem("gf.locale", value), locale);
      await mockCore(page, { tasks: [BLOCKED], routes: ROUTES });
      await page.goto("/");
      for (const name of PAGES) {
        await page.evaluate((hash) => (location.hash = hash), name);
        await expect(content(page).locator("h1, h2").first()).toBeVisible();
        await expect(content(page)).not.toContainText(/\(T\d+\)/);
      }
      expect(errors).toEqual([]);
    });
  }
}

test("the run graph names its steps in words and fits the screen", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 950 });
  await mockCore(page, { tasks: [BLOCKED], routes: ROUTES });
  await page.goto(`/#task/${BLOCKED.id}`);
  const graph = page.locator(".graph");
  await expect(graph).toContainText("Oracle review");
  await expect(graph).not.toContainText(/join_dev_qa|oracle_gate/);
  const overflow = await page.locator(".graphscroll").evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
});

test("a blocked task says why in words", async ({ page }) => {
  await mockCore(page, { tasks: [BLOCKED], routes: ROUTES });
  await page.goto(`/#task/${BLOCKED.id}`);
  await expect(content(page)).toContainText("Run blocked: rework limit reached");
});

test("the audit trail names events, steps and actors in words", async ({ page }) => {
  await mockCore(page, { tasks: [BLOCKED], routes: ROUTES });
  await page.goto("/#audit");
  const row = page.locator(".auditrow");
  await expect(row).toContainText("Step succeeded");
  await expect(row).toContainText("Join");
  await expect(row).toContainText("Release observer");
  await expect(row).not.toContainText(/workflow\.|machine:|join_dev_qa/);
});

const incident = (n) => ({
  id: `00000000-aaaa-4000-8000-${String(n).padStart(12, "0")}`,
  created_at: "2026-03-01T10:00:00+00:00",
  target: "production",
  namespace: "apps-production",
  deployment: "constant-learning",
  severity: "blocking",
  summary: `Regression ${n}`,
  signals: ["restarts"],
  run_id: RUN_ID,
  run_task_id: BLOCKED.id,
  finding_id: "f",
  generation: n,
  image_digest: "sha256:" + "1".repeat(64),
  source_sha: "1".repeat(40),
  observation_status: "finding",
  task_id: null,
  task_key: null,
  task_title: null,
  suppressed_reason: null,
});
const incidents = (n) => ({
  [`GET ${P}/incidents`]: { json: { incidents: Array.from({ length: n }, (_, i) => incident(i + 1)) } },
});

test("incident counts say they cover only the newest 200", async ({ page }) => {
  await mockCore(page, { routes: incidents(200) });
  await page.goto("/#monitor");
  await expect(content(page)).toContainText("counts cover only the newest 200");
});

test("fewer incidents carry no such note", async ({ page }) => {
  await mockCore(page, { routes: incidents(2) });
  await page.goto("/#monitor");
  await expect(page.locator("a.row")).toHaveCount(2);
  await expect(content(page)).not.toContainText("newest 200");
});

test("an incident shows the samples the core stored for its observation", async ({ page }) => {
  const item = incident(1);
  await mockCore(page, {
    routes: {
      ...incidents(1),
      [`${run}/observation`]: {
        json: {
          observation: {
            id: item.id,
            status: "finding",
            samples: { generation: 3, restarts: 2, error_ratio: 0 },
            newest_sample_at: "2026-03-01T10:00:00+00:00",
          },
        },
      },
    },
  });
  await page.goto("/#monitor/" + item.id);
  const detail = page.locator(".incident-detail");
  await expect(detail).toContainText("Restart samples: 2");
  await expect(detail).toContainText("Error ratio samples: 0");
  await expect(detail).not.toContainText("Needs OpenObserve access (T21)");
});
