import type {
  ApiErrorBody,
  ArtifactView,
  AttemptView,
  ProjectSummary,
  RunDetail,
  SessionState,
  StartRunBody,
  StartRunResult,
  TaskReadView,
} from "./types.ts";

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
  listProjects(): Promise<ProjectSummary[]>;
  listTasks(projectId: string): Promise<TaskReadView[]>;
  getTask(projectId: string, taskId: string): Promise<TaskReadView>;
  startRun(projectId: string, body: StartRunBody, idempotencyKey: string): Promise<StartRunResult>;
  getRun(projectId: string, runId: string): Promise<RunDetail>;
  listAttempts(projectId: string, runId: string): Promise<AttemptView[]>;
  listArtifacts(projectId: string, runId: string): Promise<ArtifactView[]>;
  artifactUrl(projectId: string, artifactId: string): string;
};

const enc = encodeURIComponent;

export function createClient(opts: ClientOptions = {}): OlympusClient {
  const fetchImpl: typeof fetch = opts.fetchImpl ?? ((input, init) => fetch(input, init));
  const timeoutMs = opts.timeoutMs ?? 5000;
  let csrf: string | null = null;

  async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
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
        if (response.ok) {
          if (response.status === 204) return undefined as T;
          try {
            return (await response.json()) as T;
          } catch {
            throw new ApiUnreachable("unreadable response body");
          }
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

  return {
    async session() {
      const result = await request<SessionState>("/api/v1/auth/session");
      csrf = result.csrf_token;
      return result;
    },
    async listProjects() {
      return (await request<{ projects: ProjectSummary[] }>("/api/v1/projects")).projects;
    },
    async listTasks(projectId) {
      return (await request<{ tasks: TaskReadView[] }>(`${project(projectId)}/tasks`)).tasks;
    },
    async getTask(projectId, taskId) {
      return (await request<{ task: TaskReadView }>(`${project(projectId)}/tasks/${enc(taskId)}`)).task;
    },
    async startRun(projectId, body, idempotencyKey) {
      if (csrf === null) csrf = (await this.session()).csrf_token;
      return request<StartRunResult>(`${project(projectId)}/runs`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "Idempotency-Key": idempotencyKey,
          "X-CSRF-Token": csrf,
        },
        body: JSON.stringify(body),
      });
    },
    getRun(projectId, runId) {
      return request<RunDetail>(`${project(projectId)}/runs/${enc(runId)}`);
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
}
