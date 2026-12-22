import { useEffect, useState } from "react";
import { api } from "../api";
import { useTheme } from "../ThemeContext";
import { PROGRESS_EVENT } from "../components/DailyGoal";
import type { CaptureStatus, CsvKind } from "../types";

const GOAL_KEY = "daily_goal_minutes";
const CSV_EXPORTS: { kind: CsvKind; label: string }[] = [
  { kind: "bigram_stats", label: "Bigram stats" },
  { kind: "corrections", label: "Corrections" },
  { kind: "sessions", label: "Sessions" },
];

function downloadFile(name: string, content: string, type: string) {
  const url = URL.createObjectURL(new Blob([content], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

export function Settings() {
  const { theme, toggle: toggleTheme } = useTheme();
  const [capture, setCapture] = useState<CaptureStatus | null>(null);
  const [blocklist, setBlocklist] = useState<string[]>([]);
  const [newPattern, setNewPattern] = useState("");
  const [exportJson, setExportJson] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [storeRaw, setStoreRaw] = useState(false);
  const [goal, setGoal] = useState("10");

  useEffect(() => {
    api.getCaptureStatus().then(setCapture);
    api.getBlocklist().then(setBlocklist);
    api.getStoreRawEvents().then(setStoreRaw);
    api.getSetting(GOAL_KEY).then((v) => v && setGoal(v));
  }, []);

  async function saveGoal(raw: string) {
    const m = Math.min(600, Math.max(1, Math.round(Number(raw)) || 10));
    setGoal(String(m));
    await api.setSetting(GOAL_KEY, String(m));
    window.dispatchEvent(new Event(PROGRESS_EVENT));
  }

  async function handleDownloadCsv(kind: CsvKind) {
    const csv = await api.exportCsv(kind);
    downloadFile(`typr-${kind}-${new Date().toISOString().slice(0, 10)}.csv`, csv, "text/csv");
  }

  async function toggleStoreRaw() {
    await api.setStoreRawEvents(!storeRaw);
    setStoreRaw(await api.getStoreRawEvents());
  }

  async function toggleCapture() {
    if (capture?.running) {
      setCapture(await api.stopCapture());
    } else {
      setCapture(await api.startCapture());
    }
  }

  async function addPattern() {
    if (!newPattern.trim()) return;
    await api.addBlocklist(newPattern.trim());
    setBlocklist(await api.getBlocklist());
    setNewPattern("");
  }

  async function removePattern(p: string) {
    await api.removeBlocklist(p);
    setBlocklist(await api.getBlocklist());
  }

  async function handlePreview() {
    setExportJson(exportJson ? null : await api.exportData());
  }

  async function handleCopy() {
    const json = await api.exportData();
    try {
      await navigator.clipboard.writeText(json);
    } catch {
      // Fallback for webviews that block the async clipboard API.
      const ta = document.createElement("textarea");
      ta.value = json;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
    }
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  }

  async function handleDownload() {
    const json = await api.exportData();
    const blob = new Blob([json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `typr-export-${new Date().toISOString().slice(0, 10)}.json`;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(url);
  }

  async function handleDelete() {
    if (confirm("Delete all local Typr data? This cannot be undone.")) {
      await api.deleteAllData();
      setExportJson(null);
      setCapture(await api.getCaptureStatus());
      setBlocklist(await api.getBlocklist());
    }
  }

  return (
    <div className="mx-auto max-w-2xl space-y-6">
      <header>
        <h2 className="text-3xl font-bold tracking-tight">Settings</h2>
        <p className="mt-1 text-sm" style={{ color: "var(--text-secondary)" }}>
          Everything stays on this device.
        </p>
      </header>

      <Section title="Appearance">
        <div className="flex items-center justify-between">
          <div>
            <p className="text-sm font-medium">Theme</p>
            <p className="text-xs mt-0.5" style={{ color: "var(--text-secondary)" }}>
              {theme === "dark" ? "Dark mode" : "Light mode"}
            </p>
          </div>
          <button
            onClick={toggleTheme}
            className="flex items-center gap-2 rounded-xl border border-white/10 bg-white/5 px-4 py-2 text-sm font-medium transition hover:bg-white/10"
          >
            {theme === "dark" ? (
              <>
                <IconSun /> Switch to light
              </>
            ) : (
              <>
                <IconMoon /> Switch to dark
              </>
            )}
          </button>
        </div>
      </Section>

      <Section title="Daily goal">
        <div className="flex items-center justify-between gap-4">
          <p className="text-sm" style={{ color: "var(--text-secondary)" }}>
            Minutes of practice and drills per day. Your streak counts every day
            you practice.
          </p>
          <label className="flex shrink-0 items-center gap-2 text-sm">
            <input
              type="number"
              min={1}
              max={600}
              value={goal}
              onChange={(e) => setGoal(e.target.value)}
              onBlur={(e) => saveGoal(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
              aria-label="Daily goal in minutes"
              className="w-20 rounded-lg border border-white/10 bg-transparent px-2 py-1.5 text-right"
            />
            min
          </label>
        </div>
      </Section>

      <Section title="Passive capture">
        <div className="flex items-center justify-between">
          <p className="text-sm" style={{ color: "var(--text-secondary)" }}>
            Typr learns from your everyday typing in the background. Turn it off
            anytime — practice and drills still work.
          </p>
          <Toggle on={!!capture?.running} onClick={toggleCapture} />
        </div>
        {capture?.running && (
          <p className="mt-3 text-xs" style={{ color: "var(--accent)" }}>
            {capture.paused
              ? "Capture is paused."
              : "Recording. Pause quickly with the sidebar control or your global hotkey (Ctrl/Cmd+Shift+P)."}
          </p>
        )}
        {capture?.error && (
          <p className="mt-2 text-xs" style={{ color: "var(--danger, #c0392b)" }}>
            {capture.error}
          </p>
        )}
        <div className="mt-4 flex items-center justify-between gap-4">
          <div>
            <p className="text-sm font-medium">Keep raw keystroke log</p>
            <p className="text-xs mt-0.5" style={{ color: "var(--text-secondary)" }}>
              Off by default: Typr keeps only aggregate stats. When on, the
              ordered key log is stored for 7 days, then deleted. Turning it
              off deletes it immediately.
            </p>
          </div>
          <Toggle on={storeRaw} onClick={toggleStoreRaw} />
        </div>
      </Section>

      <Section title="App blocklist">
        <p className="mb-3 text-sm" style={{ color: "var(--text-secondary)" }}>
          Windows whose title contains any of these terms are never recorded.
        </p>
        <ul className="space-y-1.5">
          {blocklist.map((p) => (
            <li
              key={p}
              className="flex items-center justify-between rounded-xl border border-white/5 bg-white/5 px-3 py-2 text-sm"
            >
              <span className="font-mono" style={{ color: "var(--text-primary)" }}>{p}</span>
              <button
                onClick={() => removePattern(p)}
                className="text-xs transition"
                style={{ color: "var(--char-error)" }}
              >
                Remove
              </button>
            </li>
          ))}
        </ul>
        <div className="mt-3 flex gap-2">
          <input
            value={newPattern}
            onChange={(e) => setNewPattern(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && addPattern()}
            placeholder="e.g. Incognito"
            className="flex-1 rounded-xl border px-3 py-2 text-sm outline-none transition focus:border-emerald-500/50"
            style={{
              borderColor: "var(--border-strong)",
              background: "var(--bg-elevated)",
              color: "var(--text-primary)",
            }}
          />
          <button
            onClick={addPattern}
            className="rounded-xl bg-white/10 px-4 py-2 text-sm font-medium transition hover:bg-white/15"
          >
            Add
          </button>
        </div>
      </Section>

      <Section title="Your data">
        <p className="mb-3 text-sm" style={{ color: "var(--text-secondary)" }}>
          Export everything Typr has learned. Bigram stats, corrections, drill
          cards, sessions, your blocklist and settings as a single JSON file. It never leaves this device unless
          you share it.
        </p>
        <div className="flex flex-wrap gap-2">
          <button
            onClick={handleCopy}
            className="rounded-xl border border-white/10 px-4 py-2 text-sm transition hover:bg-white/5"
          >
            {copied ? "Copied!" : "Copy to clipboard"}
          </button>
          <button
            onClick={handleDownload}
            className="rounded-xl border border-white/10 px-4 py-2 text-sm transition hover:bg-white/5"
          >
            Download .json
          </button>
          <button
            onClick={handlePreview}
            className="rounded-xl border border-white/10 px-4 py-2 text-sm transition hover:bg-white/5"
          >
            {exportJson ? "Hide preview" : "Preview"}
          </button>
          <button
            onClick={handleDelete}
            className="ml-auto rounded-xl border border-rose-500/30 px-4 py-2 text-sm text-rose-400 transition hover:bg-rose-500/10"
          >
            Delete all data
          </button>
        </div>
        <p className="mb-2 mt-4 text-xs" style={{ color: "var(--text-muted)" }}>
          Or as spreadsheet-friendly CSV, one file per table:
        </p>
        <div className="flex flex-wrap gap-2">
          {CSV_EXPORTS.map(({ kind, label }) => (
            <button
              key={kind}
              onClick={() => handleDownloadCsv(kind)}
              className="rounded-xl border border-white/10 px-4 py-2 text-sm transition hover:bg-white/5"
            >
              {label} .csv
            </button>
          ))}
        </div>
        {exportJson && (
          <pre className="mt-3 max-h-48 overflow-auto rounded-xl bg-slate-950/70 p-3 text-xs text-slate-400">
            {exportJson}
          </pre>
        )}
      </Section>
    </div>
  );
}

function Section({
  title,
  children,
}: {
  title: string;
  children: React.ReactNode;
}) {
  return (
    <section
      className="rounded-2xl border p-5"
      style={{
        borderColor: "var(--border-strong)",
        background: "var(--bg-surface)",
      }}
    >
      <h3 className="mb-3 text-sm font-semibold" style={{ color: "var(--text-primary)" }}>
        {title}
      </h3>
      {children}
    </section>
  );
}

function Toggle({ on, onClick }: { on: boolean; onClick: () => void }) {
  return (
    <button
      onClick={onClick}
      role="switch"
      aria-checked={on}
      className={`relative h-6 w-11 shrink-0 rounded-full transition ${
        on ? "bg-emerald-500" : "bg-slate-600"
      }`}
    >
      <span
        className={`absolute top-0.5 h-5 w-5 rounded-full bg-white shadow transition-all ${
          on ? "left-[22px]" : "left-0.5"
        }`}
      />
    </button>
  );
}

function IconSun() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41" />
    </svg>
  );
}

function IconMoon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z" />
    </svg>
  );
}
