export const POLL_INTERVAL_MS = 2000;
export const STALE_AFTER_MS = 10000;

/** Delay before the next poll after `failures` consecutive failures (1 or more). */
export function backoffMs(failures: number): number {
  return Math.min(POLL_INTERVAL_MS * 2 ** failures, 15000);
}

export function isStale(lastOkAt: number | null, now: number): boolean {
  return lastOkAt !== null && now - lastOkAt > STALE_AFTER_MS;
}

export function shouldPoll(status: string): boolean {
  return status === "running" || status === "blocked" || status === "cancelling";
}
