export interface CaptureStatus {
  running: boolean;
  paused: boolean;
  events_buffered: number;
  /** Why capture isn't receiving keys (e.g. missing macOS permission). */
  error?: string | null;
}

export interface BigramStat {
  bigram: string;
  error_count: number;
  attempt_count: number;
  delay_p50_ms: number | null;
  delay_p95_ms: number | null;
}

export interface WeakBigram {
  bigram: string;
  error_rate: number;
  /** Error rate shrunk towards a prior; `weak_bigrams` is ordered by this. */
  smoothed_error_rate: number;
  error_count: number;
  attempt_count: number;
}

export interface ErrorProfile {
  weak_bigrams: WeakBigram[];
  substitution_pairs: { typed: string; intended: string; count: number }[];
  slow_bigrams: BigramStat[];
}

export interface SessionSummary {
  id: string;
  started_at: number;
  ended_at: number | null;
  session_type: string;
  event_count: number;
}

export interface DrillCard {
  id: string;
  prompt: string;
  target_keys: string;
  ease: number;
  interval_days: number;
  repetitions: number;
  due_at: number;
}

export interface TypingMiss {
  prev: string | null;
  expected: string;
  typed: string;
  index?: number;
}

export interface TypingRun {
  kind: "practice" | "drill";
  target: string;
  duration_ms: number;
  keystrokes: number;
  misses: TypingMiss[];
  mode?: string;
}

export interface DailyProgress {
  goal_minutes: number;
  today_minutes: number;
  current_streak: number;
  best_streak: number;
}

export type CsvKind = "bigram_stats" | "corrections" | "sessions";

export interface TypingStats {
  wpm: number;
  accuracy: number;
  errors: number;
}

export interface RunRecord {
  session_id: string;
  kind: string;
  started_at: number;
  wpm: number;
  accuracy: number;
  errors: number;
  keystrokes: number;
  duration_ms: number;
  mode: string | null;
}

export interface DailySummary {
  date: string;
  avg_wpm: number;
  avg_accuracy: number;
  runs: number;
  minutes: number;
}

export type { KeyStat } from "./keyboard";
