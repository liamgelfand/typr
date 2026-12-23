export const DEFAULT_GOAL_MINUTES = 10;
export const MIN_GOAL_MINUTES = 1;
export const MAX_GOAL_MINUTES = 600;

/** Parse the goal input: blank/garbage falls back to the default, the rest is clamped to 1-600. */
export function parseGoal(raw: string): number {
  if (raw.trim() === "") return DEFAULT_GOAL_MINUTES;
  const n = Number(raw);
  if (!Number.isFinite(n)) return DEFAULT_GOAL_MINUTES;
  return Math.min(MAX_GOAL_MINUTES, Math.max(MIN_GOAL_MINUTES, Math.round(n)));
}

/** Fraction of the goal done, in [0, 1]. A missing/zero goal never divides by zero. */
export function goalFraction(todayMinutes: number, goalMinutes: number): number {
  if (!(goalMinutes > 0) || !Number.isFinite(todayMinutes)) return 0;
  return Math.min(1, Math.max(0, todayMinutes / goalMinutes));
}
