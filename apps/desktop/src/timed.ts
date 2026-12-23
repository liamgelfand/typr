/** Seconds left on a timed run (whole seconds, never negative). */
export function remainingSec(limitSec: number, elapsedMs: number): number {
  return Math.max(0, Math.ceil(limitSec - elapsedMs / 1000));
}

export function isTimeUp(limitSec: number, elapsedMs: number): boolean {
  return elapsedMs >= limitSec * 1000;
}

/** Run length to report: elapsed time, capped at the limit for timed runs. */
export function runDurationMs(elapsedMs: number, limitSec?: number): number {
  const d = Math.max(0, elapsedMs);
  return limitSec ? Math.min(d, limitSec * 1000) : d;
}
