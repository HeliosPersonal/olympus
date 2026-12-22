import { Button } from "@heroui/react";
import { useEffect, useRef, useState } from "react";
import { ApiError } from "../api/client.ts";
import type { RunView, StepView } from "../api/types.ts";
import { tr } from "./i18n.js";

const RERUN_STEPS = new Set(["failed", "rejected", "blocked"]);
const RERUN_BLOCKED_RUNS = new Set(["rework_limit_reached", "step_rejected"]);
// A step parked for one of these waits for the park to clear; the API refuses its rerun.
const PARKED = new Set(["quota_exhausted", "auth_expired"]);

/** Whether the run's state lets the step be rerun. `steps` holds every iteration of the run. */
export function canRerun(run: RunView, step: StepView, steps: StepView[]): boolean {
  const runAllows =
    run.status === "failed" ||
    run.status === "running" ||
    (run.status === "blocked" && RERUN_BLOCKED_RUNS.has(run.status_reason ?? ""));
  return (
    runAllows &&
    RERUN_STEPS.has(step.status) &&
    !PARKED.has(step.status_reason ?? "") &&
    !steps.some((other) => other.node_key === step.node_key && other.iteration > step.iteration)
  );
}

/**
 * One run action at a time. `settled` reads the screen again after every answer: a refused or lost
 * call may still have changed the run.
 */
export function useRunActions(runId: string | null, observer: boolean, settled: () => Promise<void>) {
  const [error, setError] = useState<string | null>(null);
  const inFlight = useRef(false);
  useEffect(() => setError(null), [runId]);

  async function act(call: () => Promise<unknown>) {
    if (observer || inFlight.current) return;
    inFlight.current = true;
    setError(null);
    try {
      await call();
    } catch (err) {
      setError(err instanceof ApiError ? err.message : tr("Olympus core error", "Помилка Olympus core"));
    }
    try {
      await settled();
    } finally {
      inFlight.current = false;
    }
  }

  return { error, act };
}

type ActionProps = { label: string; observer: boolean; onPress: () => void };

export function RunAction({ label, observer, onPress }: ActionProps) {
  return (
    <Button className="btn" aria-disabled={observer ? "true" : undefined} onPress={onPress}>
      {label}
    </Button>
  );
}
