import type { DailySummary, RunRecord } from "./types";

export const RANGES = [7, 30, 90] as const;
export type RangeDays = (typeof RANGES)[number];

export interface PersonalBest {
  wpm: number;
  accuracy: number;
}

/** Best WPM and best accuracy over `runs`; null when there are none. */
export function personalBest(runs: RunRecord[]): PersonalBest | null {
  if (runs.length === 0) return null;
  return {
    wpm: Math.max(...runs.map((r) => r.wpm)),
    accuracy: Math.max(...runs.map((r) => r.accuracy)),
  };
}

export interface ChartPoint {
  x: number;
  y: number;
  label: string;
  value: number;
}

/**
 * Scale a daily series into an SVG viewport, spreading points evenly across
 * the width. Unless `bounds` are given, the y range is padded around the data.
 */
export function chartPoints(
  days: DailySummary[],
  pick: (d: DailySummary) => number,
  width: number,
  height: number,
  bounds: { min?: number; max?: number } = {}
): { points: ChartPoint[]; min: number; max: number } {
  const values = days.map(pick);
  let min = bounds.min ?? (values.length ? Math.min(...values) : 0);
  let max = bounds.max ?? (values.length ? Math.max(...values) : 1);
  if (bounds.min === undefined) min = Math.max(0, Math.floor(min * 0.9));
  if (bounds.max === undefined) max = Math.ceil(max * 1.1);
  if (max <= min) max = min + 1;
  const points = days.map((d, i) => {
    const v = pick(d);
    return {
      x: days.length === 1 ? width / 2 : (i / (days.length - 1)) * width,
      y: height - ((Math.min(max, Math.max(min, v)) - min) / (max - min)) * height,
      label: d.date,
      value: v,
    };
  });
  return { points, min, max };
}

export function linePath(points: { x: number; y: number }[]): string {
  return points
    .map((p, i) => `${i === 0 ? "M" : "L"}${p.x.toFixed(1)},${p.y.toFixed(1)}`)
    .join(" ");
}
