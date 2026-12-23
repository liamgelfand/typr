import { useEffect, useState } from "react";
import { api } from "../api";
import { goalFraction } from "../goal";
import type { DailyProgress } from "../types";

/** Fired after a run is recorded so the ring updates without waiting for the poll. */
export const PROGRESS_EVENT = "typr:progress";

const R = 15;
const CIRC = 2 * Math.PI * R;

/** Today's practiced minutes vs the daily goal, plus the current streak. */
export function DailyGoal() {
  const [p, setP] = useState<DailyProgress | null>(null);

  useEffect(() => {
    const load = () => api.getDailyProgress().then(setP).catch(() => {});
    load();
    const id = setInterval(load, 30000);
    window.addEventListener(PROGRESS_EVENT, load);
    return () => {
      clearInterval(id);
      window.removeEventListener(PROGRESS_EVENT, load);
    };
  }, []);

  if (!p) return null;
  const frac = goalFraction(p.today_minutes, p.goal_minutes);
  const done = frac >= 1;
  return (
    <div
      className="mb-3 flex items-center gap-3 rounded-xl border px-3 py-2.5"
      style={{ borderColor: "var(--border)" }}
      title={`Best streak: ${p.best_streak} day${p.best_streak === 1 ? "" : "s"}`}
    >
      <svg width="38" height="38" viewBox="0 0 38 38" role="img" aria-label="Daily goal progress">
        <circle cx="19" cy="19" r={R} fill="none" stroke="var(--bg-subtle)" strokeWidth="4" />
        <circle
          cx="19"
          cy="19"
          r={R}
          fill="none"
          stroke="var(--accent)"
          strokeWidth="4"
          strokeLinecap="round"
          strokeDasharray={CIRC}
          strokeDashoffset={CIRC * (1 - frac)}
          transform="rotate(-90 19 19)"
        />
        {done && (
          <path d="M13 19l4 4 8-8" fill="none" stroke="var(--accent)" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" />
        )}
      </svg>
      <div className="text-xs leading-tight">
        <p style={{ color: "var(--text-primary)" }}>
          {Math.floor(p.today_minutes)} / {p.goal_minutes} min
        </p>
        <p style={{ color: "var(--text-muted)" }}>
          {p.current_streak > 0
            ? `${p.current_streak}-day streak`
            : "No streak yet"}
        </p>
      </div>
    </div>
  );
}
