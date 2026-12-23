import { describe, expect, it } from "vitest";
import {
  COLUMN_FINGERS,
  FINGERS,
  LAYOUTS,
  LAYOUT_IDS,
  fingerFor,
  fingerSummary,
  isLayoutId,
  worstKeys,
} from "./keyboard";

describe("layout tables", () => {
  it.each(LAYOUT_IDS)("%s has 3 rows of 10 unique keys", (id) => {
    const rows = LAYOUTS[id].rows;
    expect(rows).toHaveLength(3);
    for (const r of rows) expect(r).toHaveLength(10);
    expect(new Set(rows.flat()).size).toBe(30);
  });

  it.each(LAYOUT_IDS)("%s contains every letter a-z", (id) => {
    const keys = new Set(LAYOUTS[id].rows.flat());
    for (const c of "abcdefghijklmnopqrstuvwxyz") expect(keys.has(c)).toBe(true);
  });

  it("recognises layout ids", () => {
    expect(isLayoutId("dvorak")).toBe(true);
    expect(isLayoutId("azerty")).toBe(false);
    expect(isLayoutId(null)).toBe(false);
  });
});

describe("finger map", () => {
  it("maps columns to the eight fingers, index fingers taking two", () => {
    expect(COLUMN_FINGERS).toHaveLength(10);
    expect(new Set(COLUMN_FINGERS)).toEqual(new Set(FINGERS));
  });

  it("uses standard QWERTY fingering", () => {
    expect(fingerFor("qwerty", "a")).toBe("L-pinky");
    expect(fingerFor("qwerty", "f")).toBe("L-index");
    expect(fingerFor("qwerty", "g")).toBe("L-index");
    expect(fingerFor("qwerty", "h")).toBe("R-index");
    expect(fingerFor("qwerty", "l")).toBe("R-ring");
    expect(fingerFor("qwerty", "P")).toBe("R-pinky");
  });

  it("follows the layout, not the letter", () => {
    expect(fingerFor("dvorak", "a")).toBe("L-pinky");
    expect(fingerFor("dvorak", "s")).toBe("R-pinky");
    expect(fingerFor("colemak", "r")).toBe("L-ring");
    expect(fingerFor("qwerty", "r")).toBe("L-index");
  });

  it("returns null for keys off the letter block", () => {
    expect(fingerFor("qwerty", "1")).toBeNull();
    expect(fingerFor("qwerty", " ")).toBeNull();
  });
});

describe("key stat helpers", () => {
  it("handles empty data", () => {
    expect(worstKeys([])).toEqual([]);
    const s = fingerSummary([], "qwerty");
    expect(s).toHaveLength(8);
    expect(s.every((f) => f.attempts === 0 && f.avgDelayMs === null)).toBe(true);
  });

  it("ranks worst keys and skips thin or clean data", () => {
    const w = worstKeys([
      { key: "a", attempts: 100, errors: 5, avg_delay_ms: null },
      { key: "b", attempts: 20, errors: 10, avg_delay_ms: null },
      { key: "c", attempts: 2, errors: 2, avg_delay_ms: null },
      { key: "d", attempts: 50, errors: 0, avg_delay_ms: null },
    ]);
    expect(w.map((k) => k.key)).toEqual(["b", "a"]);
  });

  it("sums per finger with attempt-weighted delay", () => {
    const s = fingerSummary(
      [
        { key: "f", attempts: 10, errors: 1, avg_delay_ms: 100 },
        { key: "g", attempts: 30, errors: 3, avg_delay_ms: 200 },
        { key: "1", attempts: 5, errors: 5, avg_delay_ms: null },
      ],
      "qwerty"
    );
    const li = s.find((f) => f.finger === "L-index")!;
    expect(li.attempts).toBe(40);
    expect(li.errors).toBe(4);
    expect(li.errorRate).toBeCloseTo(0.1);
    expect(li.avgDelayMs).toBeCloseTo(175);
  });
});

describe("shifted punctuation", () => {
  it("maps shifted symbols to the finger of their base key", () => {
    for (const id of LAYOUT_IDS) {
      expect(fingerFor(id, ":")).toBe(fingerFor(id, ";"));
      expect(fingerFor(id, "<")).toBe(fingerFor(id, ","));
      expect(fingerFor(id, ">")).toBe(fingerFor(id, "."));
      expect(fingerFor(id, "?")).toBe(fingerFor(id, "/"));
      expect(fingerFor(id, '"')).toBe(fingerFor(id, "'"));
    }
    expect(fingerFor("qwerty", ":")).toBe("R-pinky");
    expect(fingerFor("dvorak", '"')).toBe("L-pinky");
    expect(fingerFor("qwerty", "!")).toBeNull();
  });
});
