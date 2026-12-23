export type LayoutId = "qwerty" | "dvorak" | "colemak";

export type Finger =
  | "L-pinky"
  | "L-ring"
  | "L-middle"
  | "L-index"
  | "R-index"
  | "R-middle"
  | "R-ring"
  | "R-pinky";

export const FINGERS: Finger[] = [
  "L-pinky",
  "L-ring",
  "L-middle",
  "L-index",
  "R-index",
  "R-middle",
  "R-ring",
  "R-pinky",
];

/** Standard touch-typing finger for each of the 10 letter-block columns. */
export const COLUMN_FINGERS: Finger[] = [
  "L-pinky",
  "L-ring",
  "L-middle",
  "L-index",
  "L-index",
  "R-index",
  "R-index",
  "R-middle",
  "R-ring",
  "R-pinky",
];

/** Three 10-key rows (top, home, bottom) per layout; column = finger. */
export const LAYOUTS: Record<LayoutId, { label: string; rows: string[][] }> = {
  qwerty: {
    label: "QWERTY",
    rows: [
      "qwertyuiop".split(""),
      "asdfghjkl;".split(""),
      "zxcvbnm,./".split(""),
    ],
  },
  dvorak: {
    label: "Dvorak",
    rows: [
      "',.pyfgcrl".split(""),
      "aoeuidhtns".split(""),
      ";qjkxbmwvz".split(""),
    ],
  },
  colemak: {
    label: "Colemak",
    rows: [
      "qwfpgjluy;".split(""),
      "arstdhneio".split(""),
      "zxcvbkm,./".split(""),
    ],
  },
};

export const LAYOUT_IDS = Object.keys(LAYOUTS) as LayoutId[];

export function isLayoutId(v: unknown): v is LayoutId {
  return typeof v === "string" && v in LAYOUTS;
}

/** Shifted punctuation that lives on a letter-block key, mapped to its base key. */
const SHIFTED: Record<string, string> = { ":": ";", "<": ",", ">": ".", "?": "/", '"': "'" };

/** Which finger types `ch` on `layout`, or null for keys outside the letter block. */
export function fingerFor(layout: LayoutId, ch: string): Finger | null {
  const c = SHIFTED[ch] ?? ch.toLowerCase();
  for (const row of LAYOUTS[layout].rows) {
    const i = row.indexOf(c);
    if (i >= 0) return COLUMN_FINGERS[i];
  }
  return null;
}

export interface KeyStat {
  key: string;
  attempts: number;
  errors: number;
  avg_delay_ms: number | null;
}

/** Misses per attempt, shrunk towards zero so a single early miss doesn't dominate. */
export function smoothedKeyErrorRate(attempts: number, errors: number): number {
  return errors / (attempts + 5);
}

export function worstKeys(
  stats: KeyStat[],
  limit = 8,
  minAttempts = 5
): (KeyStat & { rate: number })[] {
  return stats
    .filter((s) => s.attempts >= minAttempts && s.errors > 0)
    .map((s) => ({ ...s, rate: smoothedKeyErrorRate(s.attempts, s.errors) }))
    .sort((a, b) => b.rate - a.rate)
    .slice(0, limit);
}

export interface FingerSummary {
  finger: Finger;
  attempts: number;
  errors: number;
  errorRate: number;
  avgDelayMs: number | null;
}

/** Per-finger totals, in `FINGERS` order; fingers with no data are included with zeros. */
export function fingerSummary(stats: KeyStat[], layout: LayoutId): FingerSummary[] {
  const acc = new Map<Finger, { a: number; e: number; dw: number; dn: number }>(
    FINGERS.map((f) => [f, { a: 0, e: 0, dw: 0, dn: 0 }])
  );
  for (const s of stats) {
    const f = fingerFor(layout, s.key);
    if (!f) continue;
    const t = acc.get(f)!;
    t.a += s.attempts;
    t.e += s.errors;
    if (s.avg_delay_ms != null) {
      t.dw += s.avg_delay_ms * s.attempts;
      t.dn += s.attempts;
    }
  }
  return FINGERS.map((finger) => {
    const t = acc.get(finger)!;
    return {
      finger,
      attempts: t.a,
      errors: t.e,
      errorRate: t.a > 0 ? t.e / t.a : 0,
      avgDelayMs: t.dn > 0 ? t.dw / t.dn : null,
    };
  });
}
