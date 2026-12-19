import { ApiError, ApiUnreachable } from "./client.ts";
import type { RunView } from "./types.ts";

export type Outcome = "unauthenticated" | "denied" | "stale" | "unreachable" | "error";

const DENIED_404 = new Set(["project_not_found", "artifact_not_found", "run_not_found"]);
const STALE_409 = new Set(["stale_task_revision", "stale_workflow_revision"]);

export function classify(err: unknown): Outcome {
  if (err instanceof ApiUnreachable) return "unreachable";
  if (err instanceof ApiError) {
    if (err.status === 401) return "unauthenticated";
    if (err.status === 403) return "denied";
    if (err.status === 404 && DENIED_404.has(err.code)) return "denied";
    if (err.status === 409 && STALE_409.has(err.code)) return "stale";
  }
  return "error";
}

export function runBanner(run: RunView): null | { kind: "blocked"; reason: string } {
  return run.status === "blocked" ? { kind: "blocked", reason: run.status_reason ?? "unknown" } : null;
}
