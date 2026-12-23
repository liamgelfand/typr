import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  CODE_SYMBOLS,
  WORDS,
  drillQuality,
  generatePracticeText,
  targetBigramAccuracy,
  generateDrillText,
  generateDrillsFromWeakBigrams,
  qualityFromPerformance,
  sm2Review,
} from "./drill-engine";
import type { DrillCard, TypingMiss, WeakBigram } from "./types";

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

describe("generatePracticeText", () => {
  const weak = [{ bigram: "th" }, { bigram: "qu" }] as WeakBigram[];
  const gen = (mode: Parameters<typeof generatePracticeText>[2]) =>
    Array.from({ length: 50 }, () => generatePracticeText(weak, 14, mode).split(" "));

  it("has a large real-word bank", () => {
    expect(WORDS.length).toBeGreaterThanOrEqual(450);
    expect(WORDS.every((w) => /^[a-z]+$/.test(w))).toBe(true);
  });

  it("words mode uses only bank words (no synthetic syllables)", () => {
    const bank = new Set(WORDS);
    for (const line of gen("words")) {
      expect(line).toHaveLength(14);
      expect(line.every((w) => bank.has(w))).toBe(true);
    }
  });

  it("capitals mode is sentence-cased, punctuated words", () => {
    const bank = new Set(WORDS);
    for (const line of gen("capitals")) {
      for (const tok of line) {
        expect(tok).toMatch(/^[A-Za-z]+[,;:.?!]?$/);
        expect(bank.has(tok.replace(/[^A-Za-z]/g, "").toLowerCase())).toBe(true);
      }
      expect(line[0]).toMatch(/^[A-Z]/);
      expect(line[line.length - 1]).toMatch(/[.?!]$/);
    }
  });

  it("numbers mode mixes numbers and words", () => {
    const bank = new Set(WORDS);
    const all = gen("numbers").flat();
    expect(all.every((t) => /^\d+(\.\d+)?$/.test(t) || bank.has(t))).toBe(true);
    expect(all.some((t) => /^\d/.test(t))).toBe(true);
  });

  it("code mode only uses letters, digits and code symbols", () => {
    const ok = new Set("abcdefghijklmnopqrstuvwxyz0123456789" + CODE_SYMBOLS);
    const all = gen("code").flat();
    for (const t of all) expect([...t].every((c) => ok.has(c))).toBe(true);
    expect(all.some((t) => /[{}()[\];:=<>/\|&_\-+*]/.test(t))).toBe(true);
  });

  it("drills stay letter-only", () => {
    expect(generateDrillText("th")).toMatch(/^[a-z ]+$/);
  });
});

describe("drill grading", () => {
  const miss = (index: number, prompt: string): TypingMiss => ({
    prev: prompt[index - 1],
    expected: prompt[index],
    typed: "x",
    index,
  });
  const prompt = "the then cat"; // "th" at indexes 1 and 5

  it("is null when the bigram is absent", () => {
    expect(targetBigramAccuracy("cat", "th", [])).toBeNull();
  });

  it("counts target misses over occurrences, deduped by position", () => {
    expect(targetBigramAccuracy(prompt, "th", [])).toBe(100);
    expect(targetBigramAccuracy(prompt, "th", [miss(1, prompt)])).toBe(50);
    expect(targetBigramAccuracy(prompt, "th", [miss(1, prompt), miss(1, prompt)])).toBe(50);
    expect(
      targetBigramAccuracy(prompt, "th", [miss(1, prompt), miss(5, prompt)])
    ).toBe(0);
  });

  it("ignores misses on other bigrams", () => {
    expect(targetBigramAccuracy(prompt, "th", [miss(2, prompt), miss(10, prompt)])).toBe(100);
  });

  it("blends 70% target / 30% overall into quality", () => {
    // Perfect target, sloppy overall: 0.7*100 + 0.3*80 = 94 -> 3
    expect(drillQuality(prompt, "th", [], 80, 3)).toBe(3);
    // Missed target, perfect overall: 0.7*0 + 0.3*100 = 30 -> 0
    expect(drillQuality(prompt, "th", [miss(1, prompt), miss(5, prompt)], 100, 0)).toBe(0);
    // Clean run
    expect(drillQuality(prompt, "th", [], 100, 0)).toBe(5);
    // Bigram absent: overall only
    expect(drillQuality("cat", "th", [], 97, 1)).toBe(4);
  });
});

describe("quote mode", () => {
  it("returns a bundled, plain-ASCII quote", async () => {
    const { QUOTES } = await import("./quotes");
    expect(QUOTES.length).toBeGreaterThanOrEqual(50);
    for (const q of QUOTES) expect(/^[\x20-\x7e]+$/.test(q)).toBe(true);
    expect(QUOTES).toContain(generatePracticeText([], 14, "quote"));
  });
});
