import { test, expect } from "@playwright/test";
import { mockCore, MEMBER } from "./core-mock.js";
import { DEFAULT_GRAPH } from "./core-workflow.data.js";

// The workflow builder of the production portal (project `prototype`).
const URI = "/api/v1/projects/p1/workflow";

async function withWorkflow(page, { refuse, session } = {}) {
  let published = { revision: 4, graph: DEFAULT_GRAPH };
  const core = await mockCore(page, {
    session,
    routes: {
      [`GET ${URI}`]: (route) => route.fulfill({ json: published }),
      [`POST ${URI}`]: (route) => {
        if (refuse) return route.fulfill(refuse);
        published = { revision: published.revision + 1, graph: route.request().postDataJSON().graph };
        return route.fulfill({ status: 201, json: published });
      },
    },
  });
  return core;
}
const block = (page, name) => page.locator(".canvasblock").filter({ hasText: new RegExp(`^${name}`) });

test("the canvas shows the published graph of the project", async ({ page }) => {
  await withWorkflow(page);
  await page.goto("/#builder");
  await expect(page.locator(".workflow-builder")).toContainText("Workflow v4");
  await expect(page.locator(".canvasblock")).toHaveCount(DEFAULT_GRAPH.nodes.length);
  await expect(block(page, "Oracle review")).toContainText("Claude Code");
  // Nothing of the simulator is offered.
  await expect(page.locator(".content")).not.toContainText(/Codex|Local runtime|Runtime override/);
});

test("a block added on the canvas is published as a new revision", async ({ page }) => {
  const core = await withWorkflow(page);
  await page.goto("/#builder");
  await page.getByLabel("Connection", { exact: true }).selectOption("analysis>qa");
  await page.getByRole("button", { name: "Add block" }).click();
  await expect(page.locator(".canvasblock")).toHaveCount(DEFAULT_GRAPH.nodes.length + 1);
  await page.getByRole("button", { name: "Publish" }).click();
  await expect(page.locator(".workflow-builder")).toContainText("Workflow v5");
  const [sent] = core.posts;
  expect(sent.path).toBe(URI);
  expect(sent.csrf).toBe("csrf");
  expect(sent.body.expected_revision).toBe(4);
  expect(sent.body.graph.nodes.at(-1)).toMatchObject({ key: "qa_2", kind: "agent", role: "qa" });
  expect(sent.body.graph.edges).toContainEqual({ from: "analysis", to: "qa_2", kind: "next", max_iterations: null });
  expect(sent.body.graph.edges).toContainEqual({ from: "qa_2", to: "qa", kind: "next", max_iterations: null });
  expect(sent.body.graph.edges).toContainEqual({ from: "oracle_gate", to: "developer", kind: "rework", max_iterations: 3 });
});

test("the errors of the core are shown and the draft stays", async ({ page }) => {
  await withWorkflow(page, {
    refuse: { status: 422, json: { error: { code: "invalid_graph", message: "join needs two inputs: join_dev_qa" } } },
  });
  await page.goto("/#builder");
  await page.locator(".workflow-editor").getByRole("combobox", { name: /^Block/ }).selectOption("context");
  await page.getByLabel("Title").fill("Explore");
  await page.getByLabel("Title").blur();
  await page.getByRole("button", { name: "Publish" }).click();
  await expect(page.getByRole("alert")).toContainText("join needs two inputs");
  await expect(block(page, "Explore")).toBeVisible();
  await expect(page.locator(".workflow-builder")).toContainText("Workflow v4");
});

test("an observer reads the graph and cannot change it", async ({ page }) => {
  await withWorkflow(page, { session: { ...MEMBER, member: { ...MEMBER.member, role: "observer" } } });
  await page.goto("/#builder");
  await expect(page.locator(".canvasblock")).toHaveCount(DEFAULT_GRAPH.nodes.length);
  await expect(page.getByRole("button", { name: "Publish" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Add block" })).toBeDisabled();
});

test("the only Oracle review can be neither removed nor turned into another role", async ({ page }) => {
  await withWorkflow(page);
  await page.goto("/#builder");
  const inspector = page.locator(".workflow-editor");
  const choose = (key) => inspector.getByRole("combobox", { name: /^Block/ }).selectOption(key);
  await choose("oracle_review");
  await expect(inspector.getByLabel("Role")).toBeDisabled();
  await expect(page.getByRole("button", { name: "Remove block" })).toHaveCount(0);
  await expect(inspector.getByLabel("Move block to connection")).toHaveCount(0);
  await choose("context");
  await expect(inspector.getByLabel("Role")).toBeEnabled();
  await expect(page.getByRole("button", { name: "Remove block" })).toBeVisible();
  // A second review block stays removable.
  await page.getByRole("button", { name: "Review", exact: true }).click();
  await page.getByRole("button", { name: "Add block" }).click();
  await expect(page.getByRole("button", { name: "Remove block" })).toBeVisible();
});
