import { describe, expect, it } from "vitest";
import { goalFraction, parseGoal } from "./goal";
import { isTimeUp, remainingSec, runDurationMs } from "./timed";

describe("parseGoal", () => {
  it("clamps instead of replacing 0 with the default", () => {
    expect(parseGoal("0")).toBe(1);
    expect(parseGoal("-5")).toBe(1);
    expect(parseGoal("9999")).toBe(600);
    expect(parseGoal("12.6")).toBe(13);
  });
  it("falls back to the default for blank or garbage", () => {
    expect(parseGoal("")).toBe(10);
    expect(parseGoal("  ")).toBe(10);
    expect(parseGoal("abc")).toBe(10);
  });
});

describe("goalFraction", () => {
  it("is bounded and safe with a zero goal", () => {
    expect(goalFraction(5, 10)).toBe(0.5);
    expect(goalFraction(20, 10)).toBe(1);
    expect(goalFraction(5, 0)).toBe(0);
    expect(goalFraction(NaN, 10)).toBe(0);
    expect(goalFraction(-1, 10)).toBe(0);
  });
});

describe("timed helpers", () => {
  it("counts down and detects expiry", () => {
    expect(remainingSec(30, 0)).toBe(30);
    expect(remainingSec(30, 29_100)).toBe(1);
    expect(remainingSec(30, 31_000)).toBe(0);
    expect(isTimeUp(30, 29_999)).toBe(false);
    expect(isTimeUp(30, 30_000)).toBe(true);
  });
  it("caps duration at the limit and never goes negative", () => {
    expect(runDurationMs(31_000, 30)).toBe(30_000);
    expect(runDurationMs(12_000, 30)).toBe(12_000);
    expect(runDurationMs(12_000)).toBe(12_000);
    expect(runDurationMs(-5, 30)).toBe(0);
  });
});
