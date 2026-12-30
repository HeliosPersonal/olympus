import { test, expect } from "@playwright/test";
import { mockCore, MEMBER } from "./core-mock.js";

// Cluster settings on the integration states of the core.
const PATH = "/api/v1/integrations";
const list = (states) => ({
  [`GET ${PATH}`]: {
    json: { integrations: Object.entries(states).map(([name, state]) => ({ name, state })) },
  },
});
const STATES = {
  github: "configured",
  kubernetes: "disabled",
  infisical: "disabled",
  telemetry: "not_configured",
  telegram: "not_configured",
  agents: "configured",
};
const content = (page) => page.locator(".content");
const cards = (page, section) => page.getByRole("region", { name: section }).getByRole("article");
const card = (page, name) =>
  page.getByRole("article").filter({ has: page.getByRole("heading", { name, exact: true }) });

test("each integration has a card with its state and what the owner must do", async ({ page }) => {
  const core = await mockCore(page, { routes: list(STATES) });
  await page.goto("/#cluster");
  await expect(cards(page, "Shared connections")).toHaveCount(4);
  await expect(cards(page, "Olympus services")).toHaveCount(2);
  await expect(card(page, "GitHub")).toContainText("Configured");
  await expect(card(page, "Kubernetes")).toContainText("Disabled");
  await expect(card(page, "Kubernetes")).toContainText("no cluster access");
  await expect(card(page, "Infisical")).toContainText("Disabled");
  await expect(card(page, "OpenTelemetry")).toContainText("Not configured");
  await expect(card(page, "OpenTelemetry")).toContainText("OTEL_EXPORTER_OTLP_ENDPOINT");
  await expect(card(page, "Telegram")).toContainText("Not configured");
  await expect(card(page, "Agents")).toContainText("orchestrator");
  // Read only: nothing to edit, nothing made up.
  await expect(content(page).getByRole("textbox")).toHaveCount(0);
  await expect(content(page).getByRole("button")).toHaveCount(0);
  await expect(content(page)).not.toContainText(/simulat|ref:\/\/|https?:|demo/i);
  expect(core.requested).toContain(PATH);
});

test("an observer sees the same states", async ({ page }) => {
  const session = { ...MEMBER, member: { ...MEMBER.member, role: "observer" } };
  await mockCore(page, { session, routes: list(STATES) });
  await page.goto("/#cluster");
  await expect(card(page, "GitHub")).toContainText("Configured");
});

test("a server without the route says so instead of guessing a state", async ({ page }) => {
  await mockCore(page, { routes: { [`GET ${PATH}`]: { status: 404, contentType: "text/html", body: "Not found" } } });
  await page.goto("/#cluster");
  await expect(page.getByRole("note")).toContainText("does not answer integration status");
  await expect(page.getByRole("article")).toHaveCount(0);
});

test("a failed read is an error", async ({ page }) => {
  await mockCore(page, {
    routes: { [`GET ${PATH}`]: { status: 500, json: { error: { code: "boom", message: "boom" } } } },
  });
  await page.goto("/#cluster");
  await expect(page.getByRole("alert")).toContainText("Could not load");
  await expect(page.getByRole("article")).toHaveCount(0);
});
