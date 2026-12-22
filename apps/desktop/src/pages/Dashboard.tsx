import React, { useEffect, useState } from "react";
import {
  Bar,
  BarChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { api } from "../api";
import { KeyboardHeatmap, useKeyboardLayout } from "../components/KeyboardHeatmap";
import { TrendChart } from "../components/TrendChart";
import { fingerSummary, worstKeys } from "../keyboard";
import { RANGES, personalBest, type RangeDays } from "../trends";
import type {
  CaptureStatus,
  DailySummary,
  ErrorProfile,
  KeyStat,
  RunRecord,
  SessionSummary,
} from "../types";

export function Dashboard() {
  const [capture, setCapture] = useState<CaptureStatus | null>(null);
  const [profile, setProfile] = useState<ErrorProfile | null>(null);
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [eventCount, setEventCount] = useState(0);
  const [keyStats, setKeyStats] = useState<KeyStat[]>([]);
  const [range, setRange] = useState<RangeDays>(30);
  const [daily, setDaily] = useState<DailySummary[]>([]);
  const [runs, setRuns] = useState<RunRecord[]>([]);
  const [layout, setLayout] = useKeyboardLayout();

  useEffect(() => {
    load();
    const id = setInterval(load, 5000);
    return () => clearInterval(id);
  }, [range]);

  async function load() {
    setCapture(await api.getCaptureStatus());
    setProfile(await api.getErrorProfile());
    setSessions(await api.getSessions());
    setEventCount(await api.getEventCount());
    setKeyStats(await api.getKeyStats());
    setDaily(await api.getDailySummary(range));
    setRuns(await api.getRunHistory(range));
  }

  const best = personalBest(runs);
  const worst = worstKeys(keyStats);
  const fingers = fingerSummary(keyStats, layout);
  const maxFingerRate = Math.max(0.01, ...fingers.map((f) => f.errorRate));

  const slowData =
    profile?.slow_bigrams
      .filter((b) => b.delay_p50_ms != null)
      .slice(0, 12)
      .map((b) => ({ bigram: b.bigram, ms: Math.round(b.delay_p50_ms ?? 0) })) ??
    [];

  const sessionChart = sessions
    .slice(0, 14)
    .reverse()
    .map((s) => ({
      label: new Date(s.started_at * 1000).toLocaleDateString(undefined, {
        month: "short",
        day: "numeric",
      }),
      events: s.event_count,
    }));

  const captureLabel = !capture?.running
    ? "Off"
    : capture.paused
      ? "Paused"
      : "Recording";

  const practiceCount = sessions.filter(
    (s) => s.session_type === "practice" || s.session_type === "drill"
  ).length;

  return (
    <div className="space-y-7">
      <header>
        <h2 className="text-3xl font-bold tracking-tight">Dashboard</h2>
        <p className="mt-1 text-sm" style={{ color: "var(--text-secondary)" }}>
          Your typing profile, built locally from passive capture and practice.
        </p>
      </header>

      <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
        <Kpi label="Keystrokes logged" value={eventCount.toLocaleString()} />
        <Kpi label="Capture" value={captureLabel} tone={capture?.running && !capture.paused ? "good" : "muted"} />
        <Kpi label="Weak bigrams" value={(profile?.weak_bigrams.length ?? 0).toString()} />
        <Kpi label="Sessions" value={practiceCount.toString()} />
      </div>

      <Card
        title="Progress"
        hint="Daily average speed and accuracy from your Practice and Drill rounds. Best values are the highest single round in the selected range."
      >
        <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
          <div className="flex gap-1.5">
            {RANGES.map((r) => (
              <button
                key={r}
                onClick={() => setRange(r)}
                aria-pressed={range === r}
                className="rounded-lg border px-3 py-1 text-xs font-medium"
                style={{
                  borderColor: "var(--border-strong)",
                  background: range === r ? "var(--accent-bg)" : "transparent",
                  color: range === r ? "var(--accent)" : "var(--text-secondary)",
                }}
              >
                {r}d
              </button>
            ))}
          </div>
          <p className="text-xs" style={{ color: "var(--text-muted)" }}>
            {best
              ? `Personal best: ${best.wpm.toFixed(0)} WPM · ${best.accuracy.toFixed(1)}% accuracy`
              : "Personal best: —"}
          </p>
        </div>
        <div className="grid gap-5 lg:grid-cols-2">
          <div>
            <p className="mb-1 text-xs uppercase tracking-wider" style={{ color: "var(--text-muted)" }}>
              WPM
            </p>
            <TrendChart days={daily} pick={(d) => d.avg_wpm} unit="WPM" color="#22c55e" decimals={1} />
          </div>
          <div>
            <p className="mb-1 text-xs uppercase tracking-wider" style={{ color: "var(--text-muted)" }}>
              Accuracy (%)
            </p>
            <TrendChart
              days={daily}
              pick={(d) => d.avg_accuracy}
              unit="%"
              color="#38bdf8"
              bounds={{ max: 100 }}
              decimals={1}
            />
          </div>
        </div>
      </Card>

      <div className="grid gap-5 lg:grid-cols-2">
        <Card
          title="Worst keys"
          hint="Keys you miss most, using the second key of each letter-pair you've attempted. Needs at least 5 attempts."
        >
          {worst.length === 0 ? (
            <Empty>No problem keys yet — keep practicing.</Empty>
          ) : (
            <div className="grid gap-2 sm:grid-cols-2">
              {worst.map((k) => (
                <div
                  key={k.key}
                  className="flex items-center justify-between rounded-xl border border-white/5 bg-white/5 px-3 py-2 text-sm"
                >
                  <span className="font-mono text-base" style={{ color: "var(--accent)" }}>
                    {k.key}
                  </span>
                  <span className="text-right text-xs" style={{ color: "var(--text-muted)" }}>
                    <span className="block font-semibold" style={{ color: "var(--char-error)" }}>
                      {((k.errors / k.attempts) * 100).toFixed(0)}% missed
                    </span>
                    {k.errors} of {k.attempts}
                    {k.avg_delay_ms != null && ` · ${Math.round(k.avg_delay_ms)} ms`}
                  </span>
                </div>
              ))}
            </div>
          )}
        </Card>

        <Card
          title="By finger"
          hint="Keys grouped by the finger that normally types them on the selected layout."
        >
          {keyStats.length === 0 ? (
            <Empty>Finger stats appear once you have some typing history.</Empty>
          ) : (
            <div className="space-y-1.5">
              {fingers.map((f) => (
                <div key={f.finger} className="flex items-center gap-3 text-xs">
                  <span className="w-16 shrink-0" style={{ color: "var(--text-secondary)" }}>
                    {f.finger}
                  </span>
                  <div className="h-2 flex-1 rounded-full" style={{ background: "var(--bg-subtle)" }}>
                    <div
                      className="h-2 rounded-full"
                      style={{
                        width: `${(f.errorRate / maxFingerRate) * 100}%`,
                        background: "var(--char-error)",
                      }}
                    />
                  </div>
                  <span className="w-28 shrink-0 text-right tabular-nums" style={{ color: "var(--text-muted)" }}>
                    {f.attempts === 0
                      ? "—"
                      : `${(f.errorRate * 100).toFixed(0)}% · ${f.avgDelayMs != null ? Math.round(f.avgDelayMs) + " ms" : "n/a"}`}
                  </span>
                </div>
              ))}
            </div>
          )}
        </Card>
      </div>

      <div className="grid gap-5 lg:grid-cols-2">
        <Card
          title="Error heatmap"
          hint="Each key is shaded by how often you miss it when you press it (a miss on a letter-pair counts against its second key). Hover any key for its attempts, misses and average delay."
        >
          <KeyboardHeatmap keyStats={keyStats} layout={layout} onLayoutChange={setLayout} />
        </Card>

        <Card title="Slowest bigrams (p50 delay)">
          {slowData.length === 0 ? (
            <Empty>
              Timing builds up as you type. Slow bigrams appear once passive
              capture has some history.
            </Empty>
          ) : (
            <ResponsiveContainer width="100%" height={230}>
              <BarChart data={slowData}>
                <XAxis dataKey="bigram" tick={{ fill: "#94a3b8", fontSize: 12 }} axisLine={false} tickLine={false} />
                <YAxis tick={{ fill: "#94a3b8", fontSize: 12 }} axisLine={false} tickLine={false} />
                <Tooltip
                  cursor={{ fill: "rgba(34,197,94,0.06)" }}
                  contentStyle={{
                    background: "#0d1a14",
                    border: "1px solid rgba(42,80,56,0.7)",
                    borderRadius: 12,
                    color: "#d4ede0",
                  }}
                />
                <Bar dataKey="ms" fill="#22c55e" radius={[6, 6, 0, 0]} />
              </BarChart>
            </ResponsiveContainer>
          )}
        </Card>
      </div>

      <Card
        title="Weak letter-pairs (bigrams)"
        hint="A bigram is just two letters typed back-to-back, like “th” or “er”. These are the pairs you miss most: the percentage is how often you mistype the pair, and “N of M” is misses out of total attempts. Lower is better."
      >
        {profile?.weak_bigrams.length ? (
          <>
            <p className="mb-3 text-xs" style={{ color: "var(--text-muted)" }}>
              Pairs you get wrong most often. “th — 12% · 3 of 25” means: when
              the pair <span className="font-mono text-slate-400">th</span> came
              up 25 times, you mistyped it 3 times (12%).
            </p>
            <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
              {profile.weak_bigrams.map((w) => (
                <div
                  key={w.bigram}
                  className="flex items-center justify-between rounded-xl border border-white/5 bg-white/5 px-3 py-2.5 text-sm"
                >
                  <span className="font-mono text-base" style={{ color: "var(--accent)" }}>
                    {w.bigram}
                  </span>
                  <span className="text-right">
                    <span className="block font-semibold" style={{ color: "var(--char-error)" }}>
                      {(w.error_rate * 100).toFixed(0)}% missed
                    </span>
                    <span className="block text-xs" style={{ color: "var(--text-muted)" }}>
                      {w.error_count} of {w.attempt_count} tries
                    </span>
                  </span>
                </div>
              ))}
            </div>
          </>
        ) : (
          <Empty>
            No error patterns yet — type for a while, or run a few Practice
            rounds to seed your profile.
          </Empty>
        )}
      </Card>

      <Card
        title="Keystrokes captured per day"
        hint="An “event” is a single keystroke recorded by passive capture in the background. This chart sums those keystrokes by day. Practice and drill rounds are graded live and don’t add to this count — see the session log below for those."
      >
        {sessionChart.length === 0 ? (
          <Empty>No sessions recorded yet.</Empty>
        ) : (
          <ResponsiveContainer width="100%" height={200}>
            <BarChart data={sessionChart}>
              <XAxis dataKey="label" tick={{ fill: "#94a3b8", fontSize: 11 }} axisLine={false} tickLine={false} />
              <YAxis tick={{ fill: "#94a3b8", fontSize: 12 }} axisLine={false} tickLine={false} />
              <Tooltip
                cursor={{ fill: "rgba(34,197,94,0.06)" }}
                formatter={(v: number) => [v.toLocaleString(), "keystrokes"]}
                contentStyle={{
                  background: "#0d1a14",
                  border: "1px solid rgba(42,80,56,0.7)",
                  borderRadius: 12,
                  color: "#d4ede0",
                }}
              />
                <Bar dataKey="events" fill="#16a34a" radius={[6, 6, 0, 0]} />
            </BarChart>
          </ResponsiveContainer>
        )}
      </Card>

      <Card
        title="Session log"
        hint="Every recording or practice session, newest first. Passive sessions count keystrokes captured in the background; Practice and Drill rows show how long the round took."
      >
        {sessions.length === 0 ? (
          <Empty>No sessions yet.</Empty>
        ) : (
          <div className="divide-y divide-white/5">
            {sessions.slice(0, 12).map((s) => (
              <SessionRow key={s.id} session={s} />
            ))}
          </div>
        )}
      </Card>
    </div>
  );
}

function SessionRow({ session }: { session: SessionSummary }) {
  const start = new Date(session.started_at * 1000);
  const durationMs =
    session.ended_at != null ? (session.ended_at - session.started_at) * 1000 : null;

  const type = sessionTypeMeta(session.session_type);

  return (
    <div className="flex items-center justify-between py-2.5 text-sm">
      <div className="flex items-center gap-3">
        <span
          className="rounded-md px-2 py-0.5 text-xs font-medium"
          style={type.style}
        >
          {type.label}
        </span>
        <span style={{ color: "var(--text-secondary)" }}>
          {start.toLocaleDateString(undefined, { month: "short", day: "numeric" })}{" "}
          {start.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}
        </span>
      </div>
      <div className="text-right text-xs" style={{ color: "var(--text-muted)" }}>
        {session.session_type === "passive" ? (
          <span>{session.event_count.toLocaleString()} keystrokes</span>
        ) : (
          <span>{formatDuration(durationMs)}</span>
        )}
      </div>
    </div>
  );
}

function sessionTypeMeta(type: string): { label: string; className: string; style: React.CSSProperties } {
  switch (type) {
    case "practice":
      return { label: "Practice", className: "", style: { background: "var(--accent-bg)", color: "var(--accent)" } };
    case "drill":
      return { label: "Drill", className: "", style: { background: "var(--bg-subtle)", color: "var(--text-secondary)" } };
    default:
      return { label: "Passive", className: "", style: { background: "var(--bg-subtle)", color: "var(--text-muted)" } };
  }
}

function formatDuration(ms: number | null): string {
  if (ms == null || ms <= 0) return "—";
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return `${m}m ${s % 60}s`;
}

function Kpi({
  label,
  value,
  tone,
}: {
  label: string;
  value: string;
  tone?: "good" | "muted";
}) {
  return (
    <div
      className="rounded-2xl border p-4"
      style={{ borderColor: "var(--border-strong)", background: "var(--bg-surface)" }}
    >
      <p className="text-xs uppercase tracking-wider" style={{ color: "var(--text-muted)" }}>
        {label}
      </p>
      <p
        className={`mt-2 text-2xl font-bold tabular-nums ${tone === "good" ? "text-emerald-300" : ""}`}
        style={tone !== "good" ? { color: "var(--text-primary)" } : undefined}
      >
        {value}
      </p>
    </div>
  );
}

function Card({
  title,
  hint,
  children,
}: {
  title: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <section
      className="rounded-2xl border p-5"
      style={{ borderColor: "var(--border-strong)", background: "var(--bg-surface)" }}
    >
      <div className="mb-4 flex items-center gap-2">
        <h3 className="text-sm font-semibold" style={{ color: "var(--text-primary)" }}>
          {title}
        </h3>
        {hint && <InfoDot text={hint} />}
      </div>
      {children}
    </section>
  );
}

function InfoDot({ text }: { text: string }) {
  return (
    <span className="group relative inline-flex">
      <span
        className="flex h-4 w-4 cursor-default items-center justify-center rounded-full border text-[10px] font-bold transition group-hover:border-indigo-400/60 group-hover:text-indigo-300"
        style={{ borderColor: "var(--border-strong)", color: "var(--text-muted)" }}
      >
        i
      </span>
      <span
        className="pointer-events-none absolute left-1/2 top-full z-30 mt-2 w-64 -translate-x-1/2 rounded-xl border p-3 text-xs leading-relaxed opacity-0 shadow-2xl backdrop-blur transition-opacity duration-150 group-hover:opacity-100"
        style={{
          borderColor: "var(--border)",
          background: "var(--bg-elevated)",
          color: "var(--text-primary)",
        }}
      >
        {text}
      </span>
    </span>
  );
}

function Empty({ children }: { children: React.ReactNode }) {
  return <p className="text-sm" style={{ color: "var(--text-muted)" }}>{children}</p>;
}
