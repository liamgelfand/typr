import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api";
import { PROGRESS_EVENT } from "../components/DailyGoal";
import { PracticeVsDrills } from "../components/PracticeVsDrills";
import { RoundReview } from "../components/RoundReview";
import { TypingTest, type TypingRunResult } from "../components/TypingTest";
import {
  generatePracticeText,
  PRACTICE_MODES,
  TIMED_DURATIONS,
  type PracticeMode,
} from "../drill-engine";
import type { TypingStats, WeakBigram } from "../types";

const MODE_KEY = "typr.practiceMode";
const TIMED_KEY = "typr.timedSeconds";

function loadTimed(): number {
  try {
    const v = Number(localStorage.getItem(TIMED_KEY));
    if ((TIMED_DURATIONS as readonly number[]).includes(v)) return v;
  } catch {
    // localStorage unavailable; fall back to the default.
  }
  return 30;
}

function loadMode(): PracticeMode {
  try {
    const v = localStorage.getItem(MODE_KEY);
    if (PRACTICE_MODES.some((m) => m.id === v)) return v as PracticeMode;
  } catch {
    // localStorage unavailable; fall back to the default.
  }
  return "words";
}

interface Round {
  text: string;
  result: TypingRunResult;
  stats: TypingStats;
}

export function Practice() {
  const [mode, setMode] = useState<PracticeMode>(loadMode);
  const modeRef = useRef(mode);
  const [timedSec, setTimedSec] = useState(loadTimed);
  const [text, setText] = useState(() => generatePracticeText([], 14, mode));
  const [round, setRound] = useState(0);
  // The just-completed line, kept on screen until the user starts the next one.
  const [review, setReview] = useState<Round | null>(null);
  // Most recent rounds, newest last — drives the persistent stats + deltas.
  const [history, setHistory] = useState<Round[]>([]);
  const weakRef = useRef<WeakBigram[]>([]);

  useEffect(() => {
    api.getErrorProfile().then((p) => {
      weakRef.current = p.weak_bigrams;
      if (round === 0) setText(generatePracticeText(p.weak_bigrams, 14, modeRef.current));
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const next = useCallback(() => {
    setReview(null);
    setText(generatePracticeText(weakRef.current, 14, modeRef.current));
    setRound((r) => r + 1);
  }, []);

  const getMoreText = useCallback(
    () => generatePracticeText(weakRef.current, 8, "words"),
    []
  );

  const changeTimed = useCallback((s: number) => {
    setTimedSec(s);
    try {
      localStorage.setItem(TIMED_KEY, String(s));
    } catch {
      // Persistence is best-effort.
    }
    setReview(null);
    setRound((r) => r + 1);
  }, []);

  const changeMode = useCallback((m: PracticeMode) => {
    modeRef.current = m;
    setMode(m);
    try {
      localStorage.setItem(MODE_KEY, m);
    } catch {
      // Persistence is best-effort.
    }
    setReview(null);
    setText(generatePracticeText(weakRef.current, 14, m));
    setRound((r) => r + 1);
  }, []);

  const onComplete = useCallback(
    async (res: TypingRunResult) => {
      // Timed runs report the text actually typed (the line grows as you go).
      const typed = res.target ?? text;
      const stats = await api.recordTyping({
        kind: "practice",
        target: typed,
        duration_ms: res.durationMs,
        keystrokes: res.keystrokes,
        misses: res.misses,
      });
      const completed: Round = { text: typed, result: res, stats };
      window.dispatchEvent(new Event(PROGRESS_EVENT));
      setReview(completed);
      setHistory((h) => [...h, completed].slice(-20));
      // Refresh the profile so the next text targets current weak spots.
      api.getErrorProfile().then((p) => (weakRef.current = p.weak_bigrams));
    },
    [text]
  );

  const latest = history[history.length - 1] ?? null;
  const prev = history[history.length - 2] ?? null;

  return (
    <div className="mx-auto max-w-3xl">
      <header className="mb-6">
        <h2 className="text-3xl font-bold tracking-tight">Practice</h2>
        <p className="mt-1 text-sm" style={{ color: "var(--text-secondary)" }}>
          Free-flowing lines built from real words, weighted toward the
          letter-pairs you miss most. A wrong key is marked instantly and you
          must hit the right key to move on — no take-backs.
        </p>
      </header>

      <PracticeVsDrills active="practice" />

      <div className="mb-5 flex flex-wrap gap-2" role="group" aria-label="Practice mode">
        {PRACTICE_MODES.map((m) => (
          <button
            key={m.id}
            onClick={() => changeMode(m.id)}
            aria-pressed={mode === m.id}
            className="rounded-lg border px-3 py-1.5 text-xs font-medium transition hover:opacity-90"
            style={{
              borderColor: mode === m.id ? "var(--accent-border)" : "var(--border)",
              background: mode === m.id ? "var(--accent-bg)" : "transparent",
              color: mode === m.id ? "var(--accent)" : "var(--text-secondary)",
            }}
          >
            {m.label}
          </button>
        ))}
      </div>

      {mode === "timed" && (
        <div className="mb-5 flex flex-wrap items-center gap-2" role="group" aria-label="Time limit">
          <span className="text-xs" style={{ color: "var(--text-muted)" }}>Time</span>
          {TIMED_DURATIONS.map((s) => (
            <button
              key={s}
              onClick={() => changeTimed(s)}
              aria-pressed={timedSec === s}
              className="rounded-lg border px-3 py-1 text-xs font-medium transition hover:opacity-90"
              style={{
                borderColor: timedSec === s ? "var(--accent-border)" : "var(--border)",
                background: timedSec === s ? "var(--accent-bg)" : "transparent",
                color: timedSec === s ? "var(--accent)" : "var(--text-secondary)",
              }}
            >
              {s}s
            </button>
          ))}
        </div>
      )}

      {latest && (
        <ScoreBar latest={latest.stats} prev={prev?.stats ?? null} round={history.length} />
      )}

      {review ? (
        <div className="space-y-5">
          <RoundReview text={review.text} misses={review.result.misses} />
          <div className="flex justify-center">
            <button
              onClick={next}
              autoFocus
              className="rounded-xl px-6 py-2.5 text-sm font-semibold transition hover:opacity-90"
              style={{ background: "var(--accent)", color: "var(--bg-base)" }}
            >
              Next line →
            </button>
          </div>
          <p className="text-center text-xs" style={{ color: "var(--text-muted)" }}>
            Your score stays pinned above so you can compare it with the next
            round.
          </p>
        </div>
      ) : (
        <TypingTest
          key={`${round}-${timedSec}`}
          text={text}
          onComplete={onComplete}
          label={mode === "timed" ? `Timed test · ${timedSec}s` : mode === "quote" ? "Quote" : "Practice line"}
          timeLimitSec={mode === "timed" ? timedSec : undefined}
          getMoreText={mode === "timed" ? getMoreText : undefined}
        />
      )}
    </div>
  );
}

function ScoreBar({
  latest,
  prev,
  round,
}: {
  latest: TypingStats;
  prev: TypingStats | null;
  round: number;
}) {
  return (
    <div
      className="animate-fade-in-up mb-6 rounded-2xl border p-5"
      style={{ borderColor: "var(--border-strong)", background: "var(--bg-elevated)" }}
    >
      <div className="mb-3 flex items-center justify-between">
        <p className="text-xs font-semibold uppercase tracking-wider" style={{ color: "var(--text-muted)" }}>
          Last round{prev ? " · vs previous" : ""}
        </p>
        <p className="text-xs" style={{ color: "var(--text-muted)" }}>Round {round}</p>
      </div>
      <div className="grid grid-cols-3 gap-8">
        <Stat
          label="WPM"
          value={Math.round(latest.wpm).toString()}
          delta={prev ? latest.wpm - prev.wpm : null}
          digits={0}
          higherIsBetter
          accent
        />
        <Stat
          label="Accuracy"
          value={`${latest.accuracy.toFixed(1)}%`}
          delta={prev ? latest.accuracy - prev.accuracy : null}
          digits={1}
          unit="%"
          higherIsBetter
        />
        <Stat
          label="Errors"
          value={latest.errors.toString()}
          delta={prev ? latest.errors - prev.errors : null}
          digits={0}
          higherIsBetter={false}
          danger={latest.errors > 0}
        />
      </div>
    </div>
  );
}

function Stat({
  label,
  value,
  delta,
  digits,
  unit,
  higherIsBetter,
  accent,
  danger,
}: {
  label: string;
  value: string;
  delta?: number | null;
  digits?: number;
  unit?: string;
  higherIsBetter?: boolean;
  accent?: boolean;
  danger?: boolean;
}) {
  return (
    <div>
      <p className="text-xs uppercase tracking-wider" style={{ color: "var(--text-muted)" }}>{label}</p>
      <div className="mt-1 flex items-baseline gap-2">
        <p
          className="text-2xl font-bold tabular-nums"
          style={{
            color: accent ? "var(--accent)" : danger ? "var(--char-error)" : "var(--text-primary)",
          }}
        >
          {value}
        </p>
        {delta != null && Math.abs(delta) >= (digits === 1 ? 0.05 : 0.5) && (
          <Delta delta={delta} digits={digits ?? 0} unit={unit} higherIsBetter={!!higherIsBetter} />
        )}
      </div>
    </div>
  );
}

function Delta({
  delta,
  digits,
  unit,
  higherIsBetter,
}: {
  delta: number;
  digits: number;
  unit?: string;
  higherIsBetter: boolean;
}) {
  const up = delta > 0;
  const good = higherIsBetter ? up : !up;
  const sign = up ? "+" : "−";
  return (
    <span
      className="text-xs font-semibold"
      style={{ color: good ? "var(--accent)" : "var(--char-error)" }}
    >
      {up ? "▲" : "▼"} {sign}
      {Math.abs(delta).toFixed(digits)}
      {unit ?? ""}
    </span>
  );
}
