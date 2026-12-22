import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  generateDrillText,
  generateDrillsFromWeakBigrams,
  qualityFromPerformance,
  sm2Review,
} from "./drill-engine";
import type { DrillCard, WeakBigram } from "./types";

const card = (over: Partial<DrillCard> = {}): DrillCard => ({
  id: "drill-th",
  prompt: "the",
  target_keys: "th",
  ease: 2.5,
  interval_days: 0,
  repetitions: 0,
  due_at: 0,
  ...over,
});

describe("sm2Review", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(1_000_000 * 1000));
  });
  afterEach(() => vi.useRealTimers());

  it("resets repetitions and interval when quality < 3", () => {
    const r = sm2Review(card({ repetitions: 4, interval_days: 30 }), 2);
    expect(r.repetitions).toBe(0);
    expect(r.interval_days).toBe(1);
  });

  it("progresses intervals 1, 6, round(i * ease)", () => {
    let c = sm2Review(card(), 4);
    expect(c.interval_days).toBe(1);
    c = sm2Review(c, 4);
    expect(c.interval_days).toBe(6);
    const prevEase = c.ease;
    c = sm2Review(c, 4);
    expect(c.interval_days).toBe(Math.round(6 * prevEase));
    expect(c.repetitions).toBe(3);
  });

  it("never lets ease drop below 1.3", () => {
    let c = card({ ease: 1.35 });
    for (let i = 0; i < 5; i++) c = sm2Review(c, 0);
    expect(c.ease).toBe(1.3);
  });

  it("sets due_at from interval", () => {
    expect(sm2Review(card(), 5).due_at).toBe(1_000_000 + 86400);
  });
});

describe("qualityFromPerformance", () => {
  it("maps thresholds", () => {
    expect(qualityFromPerformance(100, 0)).toBe(5);
    expect(qualityFromPerformance(99.5, 1)).toBe(4);
    expect(qualityFromPerformance(97, 2)).toBe(4);
    expect(qualityFromPerformance(93, 5)).toBe(3);
    expect(qualityFromPerformance(88, 5)).toBe(2);
    expect(qualityFromPerformance(80, 5)).toBe(1);
    expect(qualityFromPerformance(79.9, 5)).toBe(0);
  });
});

describe("generateDrillText", () => {
  it("contains only real words and includes the bigram", () => {
    const words = generateDrillText("th").split(" ");
    expect(words).toHaveLength(14);
    expect(words.every((w) => /^[a-z]+$/.test(w))).toBe(true);
    expect(words.some((w) => w.includes("th"))).toBe(true);
  });

  it("still produces real words for an unmatched bigram", () => {
    const words = generateDrillText("qz").split(" ");
    expect(words.every((w) => /^[a-z]+$/.test(w))).toBe(true);
  });
});

describe("generateDrillsFromWeakBigrams", () => {
  const weak = (bigram: string) => ({ bigram }) as WeakBigram;

  it("builds fresh cards with ids, defaults and limit", () => {
    const cards = generateDrillsFromWeakBigrams(["th", "he", "in"].map(weak), 2);
    expect(cards.map((c) => c.id)).toEqual(["drill-th", "drill-he"]);
    for (const c of cards) {
      expect(c.ease).toBe(2.5);
      expect(c.repetitions).toBe(0);
      expect(c.interval_days).toBe(0);
      expect(c.prompt).toContain(c.target_keys);
    }
  });
});
