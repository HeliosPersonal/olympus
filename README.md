# Olympus

Interactive Helios portal prototype. Run with Node 24, Chrome and npm.

~~~sh
npm ci
npm run dev
~~~

Open http://127.0.0.1:4173. English is the default. Change language at sign-in or under Account. Demo users are **demo** (administrator) and **reader** (read-only), password **flux-demo**. Demo workspaces are per browser and shared by its two demo accounts. The API persists workspace data in SQLite under the ignored .flux directory. Refreshing the server ends the session. Existing local v1 data imports on the first administrator login to a fresh demo workspace.

## Repository guide

| Area | Start here |
|---|---|
| Current portal | [Entry point](src/main.jsx), [workflow engine](src/workflow/engine.js), [local API](src/server/portal-api.js) |
| Interface and styling | [UI](src/ui/) and [styles](src/styles/) |
| Workflow and incident handling | [Workflow](src/workflow/) and [operations](src/operations/) |
| Environment configuration and provider checks | [Deployment](src/deployment/) and [integration adapters](src/integrations/) |
| Verification | [Unit and browser tests](tests/) and [SDD tooling](tools/sdd/) |
| Product and system design | [PRD](docs/prd.md), [target architecture](docs/ad.md), and [roadmap](docs/roadmap.md) |
| Phase 0 | [Foundation](docs/foundation/README.md), including the [OpenObserve migration](docs/foundation/openobserve.md) |
| Feature specifications, architecture and tasks | [Feature dossiers](docs/features/) and [pre-implementation gate](docs/pre-implementation.md) |

## Review paths

- Use the header task switcher or Cmd/Ctrl+K, arrow keys and Enter to open tasks across projects. Breadcrumbs lead to the board or project overview. Audit entries link to the originating block.
- Create a feature, bug fix or discovery task. Each has a different required brief, priority and execution budget. Start from the backlog, process parallel branches, resume a checkpoint, request clarification or return to development from Oracle. Staging promotion stops for production approval.
- In Workflow builder, drag a block to change the layout, select a connection to insert a block, or drag a library item onto a connection. Change dependencies in the inspector, move a custom block to another connection and publish. Existing runs retain their configuration.
- Monitoring groups simulated staging and production incidents from pods, workers, PostgreSQL and RabbitMQ. The running local server records samples every 15 seconds, even with the monitoring page closed. Sample history is retained for 24 hours. Open an incident, analyze the evidence, verify the hypothesis and create its linked backlog fix.
- Cluster settings stores simulated integration configurations and credential references. Environments hosts the project-scoped Kubernetes and Infisical assistant. Choose a deployment environment and resource; its namespace comes from inventory. Inspection jobs record the environment, namespace, prompt and result. Projects previews GitHub, Infisical and dedicated namespaces for the selected deployment environments before creating a simulated project with the standard application workflow. Imported applications share apps-staging and apps-production; inventory is filtered by project as well as environment.
- Model runs, costs, traces, root-cause decisions, cluster jobs and provisioning are fixtures or simulations. Production agents, remote resources and credentials are outside this prototype.

## Google sign-in

Set GOOGLE_CLIENT_ID to a Google web OAuth client ID and register the browser origin (for example http://localhost:4173) in Google Identity Services. Use that same origin when opening the portal. Set GOOGLE_ADMIN_SUBS to the owner's Google subject ID, and optionally GOOGLE_READER_SUBS to a comma-separated list of reader subject IDs. PUBLIC_ORIGIN sets the exact external origin behind a proxy. Configure these variables in the process environment or an untracked local Vite env file, then restart Vite. Configuring Google disables demo login. The API verifies ID tokens and the nonce, assigns the configured role, and issues an HttpOnly session cookie. Unknown subjects have no access. Vite dev and preview host the API; a static-only file server cannot handle authentication.

## Verification

~~~sh
npm run build
npm test
npm run e2e
~~~

Playwright uses installed Chrome. Live Google sign-in needs configured credentials. Live cluster integrations are not exercised.

Automatic triage is enabled per project by default. Repeated simulated samples advance an incident through hypothesis, corroboration and creation of a single fix. The API keeps collecting and processing while the local server is running. Disable auto-triage from Monitoring to step through the same review manually.

Under Agents, select a role, runtime and model and save its profile. Codex, Claude Code, local and custom adapters use the same simulated invocation record. A custom adapter takes a stable adapter ID and free-form model ID. Workflow blocks can inherit or override the binding. Tasks retain their launch configuration across retries, incident triage retains its initial binding, and assistant jobs record theirs when created. These controls do not launch external CLIs.

## Exploring the demo portfolio

A project owns its backlog, workflow, agents and execution records. An environment identifies a deployment target within that project. Kubernetes namespaces are runtime details of those targets. Applications can share a namespace on Helios; changing a project does not create or select a namespace. Integration connections belong to the cluster.

Metrics aggregates the recorded usage events in the selected project and time window. Task costs include recorded retries and rework. Worker time is summed across parallel steps and can exceed elapsed time. Each task row opens the run that produced its figures.

## Infisical connection check

For **Cluster settings → Infisical → Check Infisical identity**, provide `OLYMPUS_INFISICAL_CLIENT_ID` and `OLYMPUS_INFISICAL_CLIENT_SECRET` to the server process through your local secret manager or an ignored `.env.local`. Use a dedicated machine identity for Olympus. `OLYMPUS_INFISICAL_URL` defaults to the EU cloud; the check uses the server's URL. The administrator-only check exchanges credentials for a short-lived access token and discards it immediately. It reports authentication status and does not check project permissions or fetch secret values. Keep project access limited to Constant Learning staging for the first pilot.

When creating a demo project, choose staging and production or production only. Production-only workflows still run review and require manual approval. Kubernetes targets and Infisical environments are separate bindings.

Under Environments → Environment settings, edit the available targets and namespaces and choose which targets enter the ordered deployment chain for new runs. Previous runs keep their execution graph. Any included production deployment retains manual approval.
