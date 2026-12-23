import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { isTimeUp, remainingSec, runDurationMs } from "../timed";

export interface TypingMiss {
  prev: string | null;
  expected: string;
  typed: string;
  /** Index in the target text where the miss happened (for review highlighting). */
  index: number;
}

export interface TypingRunResult {
  durationMs: number;
  keystrokes: number;
  /** Distinct target positions that were missed (one error per position). */
  errors: number;
  /** Every wrong keystroke, for the backend's corrections. */
  misses: TypingMiss[];
  /** Timed runs only: the text actually typed (the target grows as you go). */
  target?: string;
}

interface Props {
  text: string;
  onComplete: (result: TypingRunResult) => void;
  /** Shown above the typing area, e.g. "Focus: th". */
  label?: string;
  /** Timed mode: end the run this many seconds after the first keystroke. */
  timeLimitSec?: number;
  /** Timed mode: more words to append as the line runs out. */
  getMoreText?: () => string;
}

/**
 * keybr-style typing surface: validates every keystroke as it happens. A wrong
 * key turns the current letter red, counts as an error, and does NOT advance —
 * you must press the correct key to move on (backspace is ignored). Focus stays
 * on the box the whole time so you never have to click again mid-line.
 */
export function TypingTest({ text, onComplete, label, timeLimitSec, getMoreText }: Props) {
  // Timed mode appends words to the target as the user approaches its end.
  const [extra, setExtra] = useState("");
  const chars = useMemo(() => Array.from(text + extra), [text, extra]);

  const [pos, setPos] = useState(0);
  const [wrong, setWrong] = useState(false);
  const [liveErrors, setLiveErrors] = useState(0);
  const [started, setStarted] = useState(false);
  // Re-render tick so live WPM keeps moving between keystrokes.
  const [, setTick] = useState(0);
  const [focused, setFocused] = useState(false);

  const startRef = useRef<number | null>(null);
  const keystrokesRef = useRef(0);
  const missesRef = useRef<TypingMiss[]>([]);
  const erroredRef = useRef(new Set<number>());
  const composingRef = useRef(false);
  const doneRef = useRef(false);
  const finishRef = useRef<() => void>(() => {});
  const surfaceRef = useRef<HTMLDivElement>(null);

  const reset = useCallback(() => {
    setPos(0);
    setWrong(false);
    setLiveErrors(0);
    setStarted(false);
    setExtra("");
    startRef.current = null;
    keystrokesRef.current = 0;
    missesRef.current = [];
    erroredRef.current = new Set();
    composingRef.current = false;
    doneRef.current = false;
    surfaceRef.current?.focus();
  }, []);

  useEffect(() => {
    reset();
  }, [text, reset]);

  useEffect(() => {
    if (!started) return;
    const id = window.setInterval(() => {
      if (doneRef.current) window.clearInterval(id);
      else {
        setTick((t) => t + 1);
        if (
          timeLimitSec &&
          startRef.current !== null &&
          isTimeUp(timeLimitSec, performance.now() - startRef.current)
        ) {
          finishRef.current();
        }
      }
    }, 250);
    return () => window.clearInterval(id);
  }, [started, timeLimitSec]);

  /** Replay the shake CSS without remounting the surface (remounting drops focus). */
  const playShake = useCallback(() => {
    const el = surfaceRef.current;
    if (!el) return;
    el.classList.remove("animate-shake");
    void el.offsetWidth;
    el.classList.add("animate-shake");
  }, []);

  const posRef = useRef(0);
  posRef.current = pos;
  const charsRef = useRef(chars);
  charsRef.current = chars;

  const finish = useCallback(() => {
    if (doneRef.current) return;
    doneRef.current = true;
    const durationMs = runDurationMs(
      startRef.current !== null ? performance.now() - startRef.current : 0,
      timeLimitSec
    );
    // WPM/accuracy are computed once, by the backend (`record_typing`).
    onComplete({
      durationMs,
      keystrokes: keystrokesRef.current,
      errors: erroredRef.current.size,
      misses: missesRef.current,
      ...(timeLimitSec ? { target: charsRef.current.slice(0, posRef.current).join("") } : {}),
    });
  }, [onComplete, timeLimitSec]);

  finishRef.current = finish;

  useEffect(() => {
    if (!getMoreText || pos < chars.length - 40) return;
    setExtra((e) => `${e} ${getMoreText()}`);
  }, [pos, chars.length, getMoreText]);

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (doneRef.current) return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const key = e.key;
      // Dead keys and IME composition produce no real keystroke; ignore them.
      if (composingRef.current || e.nativeEvent.isComposing || key === "Dead" || key === "Process") {
        return;
      }
      if (key === "Escape") {
        e.preventDefault();
        reset();
        return;
      }
      if (key === "Backspace") {
        e.preventDefault();
        return;
      }
      if (key.length !== 1) return;
      e.preventDefault();

      // The 250ms poll can lag; a key after the deadline ends the run instead of counting.
      if (
        timeLimitSec &&
        startRef.current !== null &&
        isTimeUp(timeLimitSec, performance.now() - startRef.current)
      ) {
        e.preventDefault();
        finish();
        return;
      }

      if (startRef.current === null) {
        startRef.current = performance.now();
        setStarted(true);
      }
      keystrokesRef.current += 1;

      const expected = chars[pos];
      if (key === expected) {
        const next = pos + 1;
        setWrong(false);
        setPos(next);
        if (next >= chars.length && !getMoreText) finish();
      } else {
        missesRef.current.push({
          prev: pos > 0 ? chars[pos - 1] : null,
          expected,
          typed: key,
          index: pos,
        });
        erroredRef.current.add(pos);
        setLiveErrors(erroredRef.current.size);
        setWrong(true);
        playShake();
      }
    },
    [chars, pos, finish, playShake, reset, timeLimitSec, getMoreText]
  );

  const progress = chars.length > 0 ? Math.round((pos / chars.length) * 100) : 0;
  const liveWpm = (() => {
    if (!started || !startRef.current || pos === 0) return 0;
    const minutes = (performance.now() - startRef.current) / 60000;
    return minutes > 0 ? Math.round(pos / 5 / minutes) : 0;
  })();

  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between text-xs" style={{ color: "var(--text-muted)" }}>
        <span className="font-medium uppercase tracking-wider">
          {label ?? "Type the text below"}
        </span>
        <div className="flex items-center gap-4 font-mono">
          {timeLimitSec ? (
            <span>
              <span style={{ color: "var(--text-primary)" }}>
                {remainingSec(
                  timeLimitSec,
                  started && startRef.current !== null ? performance.now() - startRef.current : 0
                )}
              </span>{" "}
              s
            </span>
          ) : null}
          <span>
            <span style={{ color: "var(--text-primary)" }}>{liveWpm}</span> wpm
          </span>
          <span>
            <span style={{ color: liveErrors > 0 ? "var(--char-error)" : "var(--text-primary)" }}>
              {liveErrors}
            </span>{" "}
            err
          </span>
        </div>
      </div>

      <div
        ref={surfaceRef}
        tabIndex={0}
        onKeyDown={handleKeyDown}
        onCompositionStart={() => {
          composingRef.current = true;
        }}
        onCompositionEnd={() => {
          composingRef.current = false;
        }}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        className={`typing-surface relative rounded-2xl border p-7 text-2xl backdrop-blur transition ${
          wrong ? "border-rose-500/40" : ""
        } ${focused ? "ring-2" : ""}`}
        style={{
          borderColor: wrong ? undefined : "var(--border)",
          background: "var(--bg-elevated)",
          whiteSpace: "pre-wrap",
          wordBreak: "break-word",
          ...(focused
            ? {
                outlineColor: "var(--accent-border)",
                boxShadow: "0 0 0 2px var(--accent-border)",
              }
            : {}),
        }}
      >
        {chars.map((ch, i) => {
          let cls = "typing-char ";
          if (i < pos) cls += "typing-char--done";
          else if (i === pos) cls += `typing-char--active ${wrong ? "is-wrong typing-char--error" : "typing-char--pending"}`;
          else cls += "typing-char--pending";
          return (
            <span key={i} className={cls}>
              {ch}
            </span>
          );
        })}

        {!focused && (
          <div className="absolute inset-0 flex items-center justify-center rounded-2xl backdrop-blur-sm text-sm" style={{ background: "var(--bg-elevated)", color: "var(--text-secondary)", opacity: 0.92 }}>
            Click here and start typing
          </div>
        )}
      </div>

      <div className="h-1.5 w-full overflow-hidden rounded-full" style={{ background: "var(--bg-subtle)" }}>
        <div
          className="h-full rounded-full transition-[width] duration-150"
          style={{ width: `${progress}%`, background: "var(--accent)" }}
        />
      </div>
    </div>
  );
}
