import { describe, expect, it } from "vitest";
import { chartPoints, linePath, personalBest } from "./trends";
import type { DailySummary, RunRecord } from "./types";

const day = (date: string, avg_wpm: number): DailySummary => ({
  date,
  avg_wpm,
  avg_accuracy: 95,
  runs: 1,
  minutes: 1,
});

describe("trends", () => {
  it("has no personal best without runs", () => {
    expect(personalBest([])).toBeNull();
  });

  it("finds personal bests", () => {
    const runs = [
      { wpm: 40, accuracy: 99 },
      { wpm: 60, accuracy: 90 },
    ] as RunRecord[];
    expect(personalBest(runs)).toEqual({ wpm: 60, accuracy: 99 });
  });

  it("handles empty and single-point series", () => {
    expect(chartPoints([], (d) => d.avg_wpm, 100, 50).points).toEqual([]);
    const one = chartPoints([day("2026-01-01", 40)], (d) => d.avg_wpm, 100, 50);
    expect(one.points[0].x).toBe(50);
    expect(Number.isFinite(one.points[0].y)).toBe(true);
  });

  it("scales points into the viewport", () => {
    const { points } = chartPoints(
      [day("a", 10), day("b", 30)],
      (d) => d.avg_wpm,
      100,
      50,
      { min: 0, max: 40 }
    );
    expect(points[0]).toMatchObject({ x: 0, y: 37.5 });
    expect(points[1]).toMatchObject({ x: 100, y: 12.5 });
    expect(linePath(points)).toBe("M0.0,37.5 L100.0,12.5");
    expect(linePath([])).toBe("");
  });
});
