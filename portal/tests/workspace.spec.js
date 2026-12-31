import { test, expect } from "@playwright/test";
async function login(page, user = "demo") {
  await page.goto("/");
  await page.getByLabel("Username", { exact: true }).fill(user);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Control room" }),
  ).toBeVisible();
}
const nav = (page, name) =>
  page.locator("aside").getByRole("link", { name, exact: true }).click();
test("Reader can inspect but cannot write via API", async ({ page }) => {
  await login(page, "reader");
  await expect(page.getByRole("button", { name: "New task" })).toHaveCount(0);
  await nav(page, "Workflow builder");
  await expect(page.getByRole("button", { name: "Add block" })).toBeDisabled();
  const status = await page.evaluate(
    async () =>
      (
        await fetch("/api/workspace", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: "{}",
        })
      ).status,
  );
  expect(status).toBe(403);
  await nav(page, "Account");
  await page.getByLabel("Language").selectOption("uk");
  await expect(
    page.getByRole("heading", { name: "Обліковий запис", exact: true }),
  ).toBeVisible();
});
test("Trace a critical database exception to a single backlog fix and back", async ({
  page,
}) => {
  await login(page);
  await nav(page, "Monitoring");
  await page.getByRole("link", { name: /Connection pool exhausted/ }).click();
  for (const name of [
    "Analyze exception",
    "Verify hypothesis",
    "Create fix in backlog",
  ])
    await page.getByRole("button", { name }).click();
  await page.getByRole("link", { name: /^FIX-/ }).click();
  await expect(
    page.getByRole("heading", { name: "Dispose sessions after each request" }),
  ).toBeVisible();
  await page.getByRole("link", { name: /Audit trail ↗/ }).click();
  await page.getByRole("link", { name: /Incident linked/ }).click();
  await expect(page.getByText("EVENT RECORD")).toBeVisible();
  await page.keyboard.press("Control+k");
  await page.getByLabel("Find across projects").fill("CL-18");
  await page.keyboard.press("Enter");
  await expect(
    page.getByRole("heading", { name: "Review difficult words" }),
  ).toBeVisible();
});
test("Project provisioning honors integration settings and retains resource plan", async ({
  page,
}) => {
  await login(page);
  await nav(page, "Cluster settings");
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  await page.getByLabel("Enabled").uncheck();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await nav(page, "Projects");
  await page.getByRole("button", { name: "New project" }).click();
  await expect(
    page.getByRole("button", { name: "Provision demo project" }),
  ).toBeDisabled();
  await page.keyboard.press("Escape");
  await nav(page, "Cluster settings");
  await page.getByRole("button", { name: "GitHub", exact: true }).click();
  await page.getByLabel("Enabled").check();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await page
    .getByRole("combobox", { name: "Project", exact: true })
    .selectOption("helios");
  await nav(page, "Projects");
  await page.getByRole("button", { name: "New project" }).click();
  await page.getByLabel("Title", { exact: true }).fill("Atlas");
  await page.getByLabel("Project goal").fill("Track tasks");
  await page.getByRole("button", { name: "Provision demo project" }).click();
  await expect(
    page.getByRole("heading", { name: "Control room" }),
  ).toBeVisible();
  await nav(page, "Projects");
  await expect(page.getByText("atlas-production")).toBeVisible();
  const project = await page.evaluate(async () =>
    (await (await fetch("/api/workspace")).json()).data.projects.find(
      (p) => p.id === "atlas",
    ),
  );
  expect(project.targets.production).toBe("atlas-production");
  expect(project.graph.find((n) => n.id === "stage").name).toBe("Staging");
  expect(project.profiles.dev.prompt || "").toBe("");
});
test("Drag persists layout and new blocks splice into an existing link", async ({
  page,
}) => {
  await login(page);
  await nav(page, "Workflow builder");
  const node = page.locator('.react-flow__node[data-id="build"]');
  // The canvas fits itself after the nodes are measured: a drag before that is lost.
  await expect(async () => {
    const r = await node.boundingBox();
    await page.waitForTimeout(200);
    expect(await node.boundingBox()).toEqual(r);
    await page.mouse.move(r.x + 18, r.y + 15);
    await page.mouse.down();
    await page.mouse.move(r.x + 42, r.y + 50, { steps: 10 });
    await page.mouse.up();
    await expect(page.getByText("Unpublished changes")).toBeVisible({
      timeout: 1000,
    });
  }).toPass({ timeout: 15000 });
  await page
    .getByLabel("Connection", { exact: true })
    .selectOption("build>review");
  await page.getByRole("button", { name: "Add block", exact: true }).click();
  await page.getByRole("button", { name: "Publish", exact: true }).click();
  await expect(page.getByText("Published for new runs")).toBeVisible();
  const graph = await page.evaluate(
    async () =>
      (await (await fetch("/api/workspace")).json()).data.projects[0].graph,
  );
  expect(graph.find((x) => x.id === "build").pos).toBeTruthy();
  const inserted = graph.find((x) => x.name === "UI testing");
  expect(inserted.deps).toEqual(["build"]);
  expect(graph.find((x) => x.id === "review").deps).toContain(inserted.id);
});
test("Workflow builder opens a readable node and offers the full graph on a narrow screen", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await login(page);
  await page.evaluate(() => { location.hash = "builder"; });
  const canvas = page.locator(".flowcanvas");
  const currentTitle = canvas.locator(".canvasblock.current b");
  await expect(currentTitle).toBeInViewport({ ratio: 1 });
  const renderedTitleSize = () => currentTitle.evaluate((title) => {
    const viewport = title.closest(".react-flow__viewport");
    const scale = new DOMMatrixReadOnly(getComputedStyle(viewport).transform).a;
    return scale * parseFloat(getComputedStyle(title).fontSize);
  });
  await expect.poll(renderedTitleSize).toBeGreaterThanOrEqual(13);
  await expect(page.getByRole("heading", { name: "Block inspector" })).toBeVisible();
  const pageWidth = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(pageWidth).toBe(390);
  await canvas.getByRole("button", { name: "Fit View" }).click();
  await expect.poll(renderedTitleSize).toBeLessThan(13);
});
test("Observation is recorded server-side while monitoring page is closed", async ({
  page,
}) => {
  await login(page);
  await expect
    .poll(
      async () =>
        page.evaluate(
          async () =>
            (await (await fetch("/api/telemetry")).json()).samples.length,
        ),
      { timeout: 20000, intervals: [1000] },
    )
    .toBeGreaterThan(0);
  await nav(page, "Environments");
  await page.getByLabel("Investigation request").fill("Inspect slow requests");
  await page.getByRole("button", { name: "Run inspection" }).click();
  await expect(page.getByText(/Job [0-9a-f]{8}/)).toBeVisible();
});
test("Edit role runtime and verify it after reload", async ({ page }) => {
  await login(page);
  await nav(page, "Agents");
  await page.getByLabel("Execution runtime").selectOption("codex");
  await page.getByLabel("Model", { exact: true }).fill("project-codex");
  await page.getByRole("button", { name: "Save profile" }).click();
  await expect(page.getByText("Saved for new runs")).toBeVisible();
  await page.reload();
  await expect(page.getByLabel("Model", { exact: true })).toHaveValue(
    "project-codex",
  );
  await page.getByLabel("Execution runtime").selectOption("custom");
  await page.getByLabel("Model", { exact: true }).fill("my-model");
  await page.getByLabel("Adapter ID").fill("team-runner");
  await page.getByRole("button", { name: "Save profile" }).click();
  await expect(page.getByText("Saved for new runs")).toBeVisible();
});

test("Workflow stage icons and connecting lines share one centerline", async ({
  page,
}) => {
  await page.goto("/");
  for (const width of [360, 820, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    for (const lang of ["en", "uk"]) {
      await page.locator(".lang select").selectOption(lang);
      const stages = await page.locator(".logintrack li").evaluateAll((items) =>
        items.map((el) => {
          const rect = el.getBoundingClientRect(),
            icon = el.querySelector(".stage-symbol").getBoundingClientRect(),
            caption = el
              .querySelector(".stage-caption")
              .getBoundingClientRect(),
            line = getComputedStyle(el, "::after");
          return {
            center: icon.y + icon.height / 2,
            lineY: rect.y + parseFloat(line.top),
            iconRight: icon.right,
            iconLeft: icon.left,
            lineX: rect.left + parseFloat(line.left),
            length: parseFloat(line.width),
            captionY: caption.y,
            captionWidth: caption.width,
            column: rect.width,
          };
        }),
      );
      stages.forEach((s, i) => {
        expect(s.captionWidth).toBeLessThanOrEqual(s.column + 1);
        expect(s.captionY).toBeCloseTo(stages[0].captionY);
        if (i < stages.length - 1) {
          expect(s.lineY).toBeCloseTo(s.center);
          expect(s.lineX).toBeGreaterThan(s.iconRight);
          expect(s.lineX + s.length).toBeLessThan(stages[i + 1].iconLeft);
        }
      });
    }
  }
});

test("Projects scope releases and inspections independently of shared Kubernetes namespaces", async ({
  page,
}) => {
  await login(page);
  await nav(page, "Environments");
  await page.getByRole("link", { name: "Production", exact: true }).click();
  await expect(page.getByLabel("Target resource")).toContainText(
    "apps-production",
  );
  await expect(page.getByLabel("Target resource")).toContainText("chat-svc");
  await page
    .getByRole("combobox", { name: "Project", exact: true })
    .selectOption("learning");
  await expect(page.getByLabel("Target resource")).toContainText(
    "apps-production",
  );
  await expect(page.getByLabel("Target resource")).toContainText(
    "constant-learning",
  );
  await expect(page.getByLabel("Target resource")).not.toContainText(
    "chat-svc",
  );
  await page
    .getByRole("combobox", { name: "Project", exact: true })
    .selectOption("helios");
  await expect(page.getByLabel("Target resource")).toContainText(
    "infra-production",
  );
  await expect(
    page.getByRole("link", { name: "Staging", exact: true }),
  ).toHaveCount(0);
  await nav(page, "Cluster settings");
  await expect(
    page.getByRole("navigation", { name: "Breadcrumb" }),
  ).not.toContainText("Infrastructure Helios");
  await expect(page.getByLabel("Target resource")).toHaveCount(0);
});

test("Infisical reports missing server credentials and limits checks to administrators", async ({ page }) => {
  await login(page);
  await nav(page, "Cluster settings");
  await page.getByRole("button", { name: "Infisical", exact: true }).click();
  await page.getByRole("button", { name: "Check Infisical identity" }).click();
  await expect(page.getByRole("status")).toContainText("Set the Olympus Infisical credentials on the server.");
  await page.getByTitle("Sign out").click();
  await login(page, "reader");
  const status = await page.evaluate(async () => (await fetch("/api/integrations/infisical/check", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  })).status);
  expect(status).toBe(403);
});
