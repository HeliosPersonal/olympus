import type {
  ApiErrorBody,
  ApprovalSubject,
  ApprovalView,
  ArtifactView,
  AttemptView,
  BindingStatus,
  BotPreferences,
  DeliveryEvidence,
  InboxItem,
  InboxKind,
  InboxPage,
  IntakeMention,
  IntakeReceipt,
  IntakeView,
  JobAttempt,
  LinkCode,
  PauseStatus,
  ProjectSummary,
  ReplyReceipt,
  ResumeAllResult,
  ResumeRunResult,
  RerunResult,
  RunCancelResult,
  RunDetail,
  RunGraph,
  SessionState,
  StartRunBody,
  StartRunResult,
  TaskEditBody,
  TaskFilter,
  TaskQueueBody,
  TaskReadView,
  TaskStartBody,
} from "./types.ts";
import type { ProvenanceEvent } from "./provenance.ts";

export class ApiError extends Error {
  status: number;
  code: string;
  currentRevision?: number;
  constructor(status: number, code: string, message: string, currentRevision?: number) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.currentRevision = currentRevision;
  }
}

export class ApiUnreachable extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ApiUnreachable";
  }
}

export type ClientOptions = { fetchImpl?: typeof fetch; timeoutMs?: number };

export type OlympusClient = {
  session(): Promise<SessionState>;
  claimOwner(): Promise<void>;
  logout(): Promise<void>;
  listProjects(): Promise<ProjectSummary[]>;
  listTasks(projectId: string, filter?: TaskFilter): Promise<TaskReadView[]>;
  createTask(projectId: string, title: string): Promise<TaskReadView>;
  editTask(projectId: string, taskId: string, body: TaskEditBody): Promise<TaskReadView>;
  queueTask(projectId: string, taskId: string, body: TaskQueueBody): Promise<TaskReadView>;
  startTask(projectId: string, taskId: string, body: TaskStartBody, idempotencyKey: string): Promise<StartRunResult>;
  cancelRun(projectId: string, runId: string, reason: string): Promise<RunCancelResult>;
  rerunFromStep(projectId: string, runId: string, nodeKey: string): Promise<RerunResult>;
  getTask(projectId: string, taskId: string): Promise<TaskReadView>;
  startRun(projectId: string, body: StartRunBody, idempotencyKey: string): Promise<StartRunResult>;
  getRun(projectId: string, runId: string): Promise<RunDetail>;
  getRunGraph(
    projectId: string,
    runId: string,
    etag?: string,
  ): Promise<{ status: 200; body: RunGraph; etag: string } | { status: 304 }>;
  listAttempts(projectId: string, runId: string): Promise<AttemptView[]>;
  listArtifacts(projectId: string, runId: string): Promise<ArtifactView[]>;
  artifactUrl(projectId: string, artifactId: string): string;
};

const enc = encodeURIComponent;

// The client's method set is closed, so the task cancel and the other reads are functions beside it.
const sourceRevisions = new WeakMap<OlympusClient, (projectId: string) => Promise<string>>();

export function sourceRevision(client: OlympusClient, projectId: string): Promise<string> {
  const read = sourceRevisions.get(client);
  if (!read) return Promise.reject(new Error("not a client of createClient"));
  return read(projectId);
}

const taskCancels = new WeakMap<OlympusClient, (projectId: string, taskId: string) => Promise<TaskReadView>>();

export function cancelTask(client: OlympusClient, projectId: string, taskId: string): Promise<TaskReadView> {
  const cancel = taskCancels.get(client);
  if (!cancel) return Promise.reject(new Error("not a client of createClient"));
  return cancel(projectId, taskId);
}

const deliveryReads = new WeakMap<OlympusClient, (projectId: string, runId: string) => Promise<DeliveryEvidence>>();

export function getDelivery(client: OlympusClient, projectId: string, runId: string): Promise<DeliveryEvidence> {
  const read = deliveryReads.get(client);
  if (!read) return Promise.reject(new Error("not a client of createClient"));
  return read(projectId, runId);
}

type InboxReads = {
  list(filter: { kind?: InboxKind }): Promise<InboxPage>;
  get(itemId: string): Promise<InboxItem>;
};

const inboxReads = new WeakMap<OlympusClient, InboxReads>();

export function listInbox(client: OlympusClient, filter: { kind?: InboxKind } = {}): Promise<InboxPage> {
  const reads = inboxReads.get(client);
  if (!reads) return Promise.reject(new Error("not a client of createClient"));
  return reads.list(filter);
}

export function getInboxItem(client: OlympusClient, itemId: string): Promise<InboxItem> {
  const reads = inboxReads.get(client);
  if (!reads) return Promise.reject(new Error("not a client of createClient"));
  return reads.get(itemId);
}

type BindingCalls = {
  create(): Promise<LinkCode>;
  get(): Promise<BindingStatus>;
  confirm(bindingId: string): Promise<void>;
  revoke(bindingId: string): Promise<void>;
};

const bindingCalls = new WeakMap<OlympusClient, BindingCalls>();

function binding(client: OlympusClient): BindingCalls {
  const calls = bindingCalls.get(client);
  if (!calls) throw new Error("not a client of createClient");
  return calls;
}

export const createLinkCode = async (client: OlympusClient) => binding(client).create();
export const getBinding = async (client: OlympusClient) => binding(client).get();
export const confirmBinding = async (client: OlympusClient, bindingId: string) => binding(client).confirm(bindingId);
export const revokeBinding = async (client: OlympusClient, bindingId: string) => binding(client).revoke(bindingId);

type OwnerCalls = {
  preferences(): Promise<BotPreferences>;
  save(preferences: BotPreferences): Promise<BotPreferences>;
  pause(): Promise<PauseStatus>;
  resumeAll(): Promise<ResumeAllResult>;
  resumeRun(projectId: string, runId: string): Promise<ResumeRunResult>;
  provenance(projectId: string, runId: string): Promise<Provenance>;
};

type Provenance = { steered_from_telegram: boolean; events: ProvenanceEvent[] };

const ownerCalls = new WeakMap<OlympusClient, OwnerCalls>();

function owner(client: OlympusClient): OwnerCalls {
  const calls = ownerCalls.get(client);
  if (!calls) throw new Error("not a client of createClient");
  return calls;
}

export const getPreferences = async (client: OlympusClient) => owner(client).preferences();
export const savePreferences = async (client: OlympusClient, preferences: BotPreferences) =>
  owner(client).save(preferences);
export const getPause = async (client: OlympusClient) => owner(client).pause();
export const resumeAll = async (client: OlympusClient) => owner(client).resumeAll();
export const resumeRun = async (client: OlympusClient, projectId: string, runId: string) =>
  owner(client).resumeRun(projectId, runId);
export const getProvenance = async (client: OlympusClient, projectId: string, runId: string) =>
  owner(client).provenance(projectId, runId);

type ApprovalCalls = {
  get(projectId: string, runId: string, nodeKey: string): Promise<ApprovalView>;
  approve(projectId: string, runId: string, nodeKey: string, subject: ApprovalSubject): Promise<void>;
};

const approvalCalls = new WeakMap<OlympusClient, ApprovalCalls>();

function approvals(client: OlympusClient): ApprovalCalls {
  const calls = approvalCalls.get(client);
  if (!calls) throw new Error("not a client of createClient");
  return calls;
}

export const getApproval = async (client: OlympusClient, projectId: string, runId: string, nodeKey: string) =>
  approvals(client).get(projectId, runId, nodeKey);
export const approveRelease = async (
  client: OlympusClient,
  projectId: string,
  runId: string,
  nodeKey: string,
  subject: ApprovalSubject,
) => approvals(client).approve(projectId, runId, nodeKey, subject);

type IntakeCalls = {
  submit(projectId: string, text: string, key: string): Promise<IntakeReceipt>;
  read(projectId: string, taskId: string): Promise<IntakeView>;
  reply(projectId: string, taskId: string, threadId: string, text: string, key: string): Promise<ReplyReceipt>;
  retry(projectId: string, taskId: string, jobId: string, expectedAttempt: number): Promise<JobAttempt>;
  resolve(
    projectId: string,
    taskId: string,
    proposalId: string,
    action: "apply" | "dismiss",
    expectedRevision: number,
  ): Promise<IntakeReceipt>;
  mentions(projectId: string): Promise<{ items: IntakeMention[] }>;
  markRead(projectId: string, mentionId: string): Promise<void>;
};

const intakeCalls = new WeakMap<OlympusClient, IntakeCalls>();

function intake(client: OlympusClient): IntakeCalls {
  const calls = intakeCalls.get(client);
  if (!calls) throw new Error("not a client of createClient");
  return calls;
}

export const submitFreeText = async (client: OlympusClient, projectId: string, text: string, key: string) =>
  intake(client).submit(projectId, text, key);
export const getIntake = async (client: OlympusClient, projectId: string, taskId: string) =>
  intake(client).read(projectId, taskId);
export const replyToThread = async (
  client: OlympusClient,
  projectId: string,
  taskId: string,
  threadId: string,
  text: string,
  key: string,
) => intake(client).reply(projectId, taskId, threadId, text, key);
export const retryIntakeJob = async (
  client: OlympusClient,
  projectId: string,
  taskId: string,
  jobId: string,
  expectedAttempt: number,
) => intake(client).retry(projectId, taskId, jobId, expectedAttempt);
export const resolveProposal = async (
  client: OlympusClient,
  projectId: string,
  taskId: string,
  proposalId: string,
  action: "apply" | "dismiss",
  expectedRevision: number,
) => intake(client).resolve(projectId, taskId, proposalId, action, expectedRevision);
export const unreadMentions = async (client: OlympusClient, projectId: string) => intake(client).mentions(projectId);
export const markMentionRead = async (client: OlympusClient, projectId: string, mentionId: string) =>
  intake(client).markRead(projectId, mentionId);

type RawCalls = {
  get<T>(path: string): Promise<T>;
  post<T>(path: string, body: unknown): Promise<T>;
};

const rawCalls = new WeakMap<OlympusClient, RawCalls>();

function raw(client: OlympusClient): RawCalls {
  const calls = rawCalls.get(client);
  if (!calls) throw new Error("not a client of createClient");
  return calls;
}

/** A read of a route the client has no method for, with the same session and `ApiError`. */
export const apiGet = async <T = unknown>(client: OlympusClient, path: string): Promise<T> => raw(client).get<T>(path);
/** A write of such a route, with the CSRF token. */
export const apiPost = async <T = unknown>(client: OlympusClient, path: string, body: unknown): Promise<T> =>
  raw(client).post<T>(path, body);

export function createClient(opts: ClientOptions = {}): OlympusClient {
  const fetchImpl: typeof fetch = opts.fetchImpl ?? ((input, init) => fetch(input, init));
  const timeoutMs = opts.timeoutMs ?? 5000;
  let csrf: string | null = null;

  async function json<T>(response: Response): Promise<T> {
    if (response.status === 204) return undefined as T;
    try {
      return (await response.json()) as T;
    } catch {
      throw new ApiUnreachable("unreadable response body");
    }
  }

  // `read` turns a 2xx answer, and a 304 to a conditional request, into the result.
  async function request<T>(
    path: string,
    init: RequestInit = {},
    read: (response: Response) => Promise<T> = json,
  ): Promise<T> {
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<never>((_resolve, reject) => {
      timer = setTimeout(() => {
        controller.abort();
        reject(new ApiUnreachable(`request timed out after ${timeoutMs} ms`));
      }, timeoutMs);
    });
    try {
      const call = (async () => {
        let response: Response;
        try {
          response = await fetchImpl(path, {
            ...init,
            credentials: "same-origin",
            signal: controller.signal,
          });
        } catch (err) {
          throw new ApiUnreachable(err instanceof Error ? err.message : "network failure");
        }
        if (response.ok || (response.status === 304 && new Headers(init.headers).has("If-None-Match"))) {
          return read(response);
        }
        let body: Partial<ApiErrorBody> | null = null;
        try {
          body = (await response.json()) as Partial<ApiErrorBody>;
        } catch {
          body = null;
        }
        const error = body?.error;
        throw new ApiError(
          response.status,
          error?.code ?? "http_error",
          error?.message ?? `HTTP ${response.status}`,
          error?.current_revision,
        );
      })();
      call.catch(() => {});
      return await Promise.race([call, timeout]);
    } finally {
      clearTimeout(timer);
    }
  }

  const project = (id: string) => `/api/v1/projects/${enc(id)}`;
  const task = (projectId: string, taskId: string) => `${project(projectId)}/tasks/${enc(taskId)}`;

  async function post<T>(path: string, body: unknown, headers: Record<string, string> = {}): Promise<T> {
    if (csrf === null) {
      const session = await request<SessionState>("/api/v1/auth/session");
      csrf = session.csrf_token;
    }
    return request<T>(path, {
      method: "POST",
      headers: { "Content-Type": "application/json", ...headers, "X-CSRF-Token": csrf },
      body: JSON.stringify(body),
    });
  }

  const client: OlympusClient = {
    async session() {
      const result = await request<SessionState>("/api/v1/auth/session");
      csrf = result.csrf_token;
      return result;
    },
    async claimOwner() {
      await post("/api/v1/auth/claim-owner", {});
    },
    async logout() {
      await post<void>("/api/v1/auth/logout", {});
      csrf = null;
    },
    async listProjects() {
      return (await request<{ projects: ProjectSummary[] }>("/api/v1/projects")).projects;
    },
    async listTasks(projectId, filter = {}) {
      const query = new URLSearchParams(
        Object.entries(filter).filter((entry): entry is [string, string] => Boolean(entry[1])),
      ).toString();
      const path = `${project(projectId)}/tasks${query && `?${query}`}`;
      return (await request<{ tasks: TaskReadView[] }>(path)).tasks;
    },
    async getTask(projectId, taskId) {
      return (await request<{ task: TaskReadView }>(task(projectId, taskId))).task;
    },
    async createTask(projectId, title) {
      return (await post<{ task: TaskReadView }>(`${project(projectId)}/tasks`, { title })).task;
    },
    async editTask(projectId, taskId, body) {
      return (await post<{ task: TaskReadView }>(`${task(projectId, taskId)}/edit`, body)).task;
    },
    async queueTask(projectId, taskId, body) {
      return (await post<{ task: TaskReadView }>(`${task(projectId, taskId)}/queue`, body)).task;
    },
    startTask(projectId, taskId, body, idempotencyKey) {
      return post<StartRunResult>(`${task(projectId, taskId)}/start`, body, { "Idempotency-Key": idempotencyKey });
    },
    cancelRun(projectId, runId, reason) {
      return post<RunCancelResult>(`${project(projectId)}/runs/${enc(runId)}/cancel`, { reason });
    },
    rerunFromStep(projectId, runId, nodeKey) {
      return post<RerunResult>(`${project(projectId)}/runs/${enc(runId)}/rerun`, { node_key: nodeKey });
    },
    startRun(projectId, body, idempotencyKey) {
      return post<StartRunResult>(`${project(projectId)}/runs`, body, { "Idempotency-Key": idempotencyKey });
    },
    getRun(projectId, runId) {
      return request<RunDetail>(`${project(projectId)}/runs/${enc(runId)}`);
    },
    getRunGraph(projectId, runId, etag) {
      return request(
        `${project(projectId)}/runs/${enc(runId)}/graph`,
        etag ? { headers: { "If-None-Match": etag } } : {},
        async (response) => {
          if (response.status === 304) return { status: 304 as const };
          return {
            status: 200 as const,
            body: await json<RunGraph>(response),
            etag: response.headers.get("ETag") ?? "",
          };
        },
      );
    },
    async listAttempts(projectId, runId) {
      return (await request<{ attempts: AttemptView[] }>(`${project(projectId)}/runs/${enc(runId)}/attempts`)).attempts;
    },
    async listArtifacts(projectId, runId) {
      return (await request<{ artifacts: ArtifactView[] }>(`${project(projectId)}/runs/${enc(runId)}/artifacts`)).artifacts;
    },
    artifactUrl(projectId, artifactId) {
      return `${project(projectId)}/artifacts/${enc(artifactId)}`;
    },
  };
  rawCalls.set(client, { get: (path) => request(path), post: (path, body) => post(path, body) });
  sourceRevisions.set(client, async (projectId) =>
    (await request<{ source_revision: string }>(`${project(projectId)}/source-revision`)).source_revision,
  );
  taskCancels.set(client, async (projectId, taskId) => {
    return (await post<{ task: TaskReadView }>(`${task(projectId, taskId)}/cancel`, {})).task;
  });
  deliveryReads.set(client, (projectId, runId) =>
    request<DeliveryEvidence>(`${project(projectId)}/runs/${enc(runId)}/delivery`),
  );
  inboxReads.set(client, {
    list: ({ kind }) => request<InboxPage>(`/api/v1/inbox${kind ? `?kind=${enc(kind)}` : ""}`),
    get: async (itemId) => (await request<{ item: InboxItem }>(`/api/v1/inbox/${enc(itemId)}`)).item,
  });
  const run = (projectId: string, runId: string) => `${project(projectId)}/runs/${enc(runId)}`;
  approvalCalls.set(client, {
    get: async (projectId, runId, nodeKey) =>
      (await request<{ approval: ApprovalView }>(`${run(projectId, runId)}/approval/${enc(nodeKey)}`)).approval,
    approve: (projectId, runId, nodeKey, subject) =>
      post<void>(`${run(projectId, runId)}/steps/${enc(nodeKey)}/decision`, {
        decision: "approved",
        subject,
        comment: "",
      }),
  });
  const bindingPath = "/api/v1/owner-channel/binding";
  bindingCalls.set(client, {
    create: () => post<LinkCode>(`${bindingPath}/code`, {}),
    get: () => request<BindingStatus>(bindingPath),
    confirm: (id) => post<void>(`${bindingPath}/${enc(id)}/confirm`, {}),
    revoke: (id) => post<void>(`${bindingPath}/${enc(id)}/revoke`, {}),
  });
  const ownerPath = "/api/v1/owner-channel";
  ownerCalls.set(client, {
    preferences: () => request<BotPreferences>(`${ownerPath}/preferences`),
    save: (preferences) => post<BotPreferences>(`${ownerPath}/preferences`, preferences),
    pause: () => request<PauseStatus>(`${ownerPath}/pause`),
    resumeAll: () => post<ResumeAllResult>(`${ownerPath}/resume`, {}),
    resumeRun: (projectId, runId) =>
      post<ResumeRunResult>(`${project(projectId)}/runs/${enc(runId)}/resume`, {}),
    provenance: (projectId, runId) => request<Provenance>(`${project(projectId)}/runs/${enc(runId)}/provenance`),
  });
  intakeCalls.set(client, {
    submit: (projectId, text, key) =>
      post<IntakeReceipt>(`${project(projectId)}/tasks/free-text`, { text }, { "Idempotency-Key": key }),
    read: (projectId, taskId) => request<IntakeView>(`${task(projectId, taskId)}/intake`),
    reply: (projectId, taskId, threadId, text, key) =>
      post<ReplyReceipt>(
        `${task(projectId, taskId)}/intake/threads/${enc(threadId)}/replies`,
        { text },
        { "Idempotency-Key": key },
      ),
    retry: (projectId, taskId, jobId, expectedAttempt) =>
      post<JobAttempt>(`${task(projectId, taskId)}/intake/jobs/${enc(jobId)}/retry`, {
        expected_attempt: expectedAttempt,
      }),
    resolve: (projectId, taskId, proposalId, action, expectedRevision) =>
      post<IntakeReceipt>(`${task(projectId, taskId)}/intake/proposals/${enc(proposalId)}/resolve`, {
        action,
        expected_revision: expectedRevision,
      }),
    mentions: (projectId) => request<{ items: IntakeMention[] }>(`${project(projectId)}/tasks/intake-mentions`),
    markRead: (projectId, mentionId) =>
      post<void>(`${project(projectId)}/tasks/intake-mentions/${enc(mentionId)}/read`, undefined),
  });
  return client;
}
