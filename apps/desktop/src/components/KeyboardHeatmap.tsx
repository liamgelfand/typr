import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  LAYOUTS,
  LAYOUT_IDS,
  isLayoutId,
  type KeyStat,
  type LayoutId,
} from "../keyboard";

const LAYOUT_STORAGE_KEY = "typr.keyboardLayout";

/** Selected keyboard layout, persisted in localStorage. */
export function useKeyboardLayout(): [LayoutId, (l: LayoutId) => void] {
  const [layout, setLayout] = useState<LayoutId>(() => {
    try {
      const v = localStorage.getItem(LAYOUT_STORAGE_KEY);
      return isLayoutId(v) ? v : "qwerty";
    } catch {
      return "qwerty";
    }
  });
  const update = useCallback((l: LayoutId) => {
    setLayout(l);
    try {
      localStorage.setItem(LAYOUT_STORAGE_KEY, l);
    } catch {
      /* storage unavailable; keep the in-memory choice */
    }
  }, []);
  return [layout, update];
}

/** Keys with fewer attempts than this are not coloured (too little data). */
const MIN_ATTEMPTS = 3;

const TOOLTIP_GAP = 8;

interface Props {
  keyStats: KeyStat[];
  layout: LayoutId;
  onLayoutChange: (layout: LayoutId) => void;
}

interface HoverState {
  char: string;
  data?: KeyStat;
  placement: "above" | "below";
  anchor: DOMRect;
}

export function KeyboardHeatmap({ keyStats, layout, onLayoutChange }: Props) {
  const byChar = useMemo(() => {
    const map: Record<string, KeyStat> = {};
    for (const k of keyStats) map[k.key.toLowerCase()] = k;
    return map;
  }, [keyStats]);

  const rateOf = (k?: KeyStat) =>
    k && k.attempts >= MIN_ATTEMPTS ? k.errors / k.attempts : 0;

  const maxRate = Math.max(0.01, ...Object.values(byChar).map(rateOf));

  const [hover, setHover] = useState<HoverState | null>(null);
  const anchorRefs = useRef<Record<string, HTMLDivElement | null>>({});

  const syncHoverRect = useCallback(() => {
    setHover((prev) => {
      if (!prev) return null;
      const el = anchorRefs.current[prev.char];
      if (!el) return null;
      return { ...prev, anchor: el.getBoundingClientRect() };
    });
  }, []);

  useEffect(() => {
    if (!hover) return;
    window.addEventListener("scroll", syncHoverRect, true);
    window.addEventListener("resize", syncHoverRect);
    return () => {
      window.removeEventListener("scroll", syncHoverRect, true);
      window.removeEventListener("resize", syncHoverRect);
    };
  }, [hover, syncHoverRect]);

  function heatStyle(rate: number): React.CSSProperties {
    const t = Math.min(1, rate / maxRate);
    if (rate === 0) {
      return {
        background: "var(--heatmap-key-bg)",
        color: "var(--heatmap-key-text)",
      };
    }
    return {
      background: `rgba(244, 63, 94, ${0.12 + t * 0.6})`,
      color:
        t > 0.45
          ? "var(--heatmap-key-text-hot)"
          : "var(--heatmap-key-text-warm)",
      boxShadow: t > 0.6 ? "0 0 18px rgba(244,63,94,0.35)" : undefined,
    };
  }

  function showTooltip(char: string, rowIndex: number) {
    const el = anchorRefs.current[char];
    if (!el) return;
    setHover({
      char,
      data: byChar[char],
      placement: rowIndex === 0 ? "below" : "above",
      anchor: el.getBoundingClientRect(),
    });
  }

  return (
    <div className="w-full">
      <div className="mb-2 flex justify-end">
        <select
          aria-label="Keyboard layout"
          value={layout}
          onChange={(e) => onLayoutChange(e.target.value as LayoutId)}
          className="rounded-lg border px-2 py-1 text-xs"
          style={{
            borderColor: "var(--border-strong)",
            background: "var(--bg-surface)",
            color: "var(--text-primary)",
          }}
        >
          {LAYOUT_IDS.map((id) => (
            <option key={id} value={id}>
              {LAYOUTS[id].label}
            </option>
          ))}
        </select>
      </div>
      <div className="overflow-x-auto">
        <div className="flex flex-col items-center gap-1.5 min-w-fit mx-auto px-2 py-2">
          {LAYOUTS[layout].rows.map((row, ri) => (
            <div key={ri} className="flex gap-1.5" style={{ paddingLeft: ri * 16 }}>
              {row.map((key) => {
                const data = byChar[key];
                const rate = rateOf(data);
                return (
                  <div
                    key={key}
                    ref={(el) => {
                      anchorRefs.current[key] = el;
                    }}
                    className="relative"
                    onMouseEnter={() => showTooltip(key, ri)}
                    onMouseLeave={() =>
                      setHover((h) => (h?.char === key ? null : h))
                    }
                  >
                    <div
                      className="flex h-10 w-10 items-center justify-center rounded-lg text-sm font-medium transition"
                      style={heatStyle(rate)}
                    >
                      {key}
                    </div>
                  </div>
                );
              })}
            </div>
          ))}
        </div>
      </div>
      <p className="mt-3 text-center text-xs" style={{ color: "var(--text-muted)" }}>
        Warmer keys are missed more often when you press them. Hover a key for
        the breakdown.
      </p>
      {hover &&
        createPortal(
          <KeyTooltip
            char={hover.char}
            data={hover.data}
            placement={hover.placement}
            anchor={hover.anchor}
          />,
          document.body
        )}
    </div>
  );
}

function KeyTooltip({
  char,
  data,
  placement,
  anchor,
}: {
  char: string;
  data?: KeyStat;
  placement: "above" | "below";
  anchor: DOMRect;
}) {
  const below = placement === "below";
  const centerX = anchor.left + anchor.width / 2;
  const top = below ? anchor.bottom + TOOLTIP_GAP : anchor.top - TOOLTIP_GAP;
  const transform = below ? "translate(-50%, 0)" : "translate(-50%, -100%)";

  return (
    <div
      className="pointer-events-none fixed z-[9999] w-56 rounded-xl border p-3 text-left shadow-lg backdrop-blur"
      style={{
        left: centerX,
        top,
        transform,
        borderColor: "var(--border)",
        background: "var(--bg-elevated)",
      }}
    >
      <div className="flex items-baseline justify-between">
        <span
          className="font-mono text-base font-semibold"
          style={{ color: "var(--text-primary)" }}
        >
          {char.toUpperCase()}
        </span>
        {data ? (
          <span className="text-xs" style={{ color: "var(--char-error)" }}>
            {data.attempts > 0
              ? ((data.errors / data.attempts) * 100).toFixed(0)
              : 0}
            % missed
          </span>
        ) : (
          <span className="text-xs" style={{ color: "var(--text-muted)" }}>
            no data
          </span>
        )}
      </div>
      {data ? (
        <p className="mt-1 text-xs" style={{ color: "var(--text-secondary)" }}>
          {data.errors} miss{data.errors === 1 ? "" : "es"} in {data.attempts}{" "}
          attempt{data.attempts === 1 ? "" : "s"}
          {data.avg_delay_ms != null &&
            ` · ${Math.round(data.avg_delay_ms)} ms avg delay`}
          .
        </p>
      ) : (
        <p className="mt-1 text-xs" style={{ color: "var(--text-secondary)" }}>
          Nothing recorded for this key yet. Keep typing.
        </p>
      )}
      <span
        className={`absolute left-1/2 h-2 w-2 -translate-x-1/2 rotate-45 ${
          below
            ? "bottom-full translate-y-1 border-l border-t"
            : "top-full -translate-y-1 border-b border-r"
        }`}
        style={{ borderColor: "var(--border)", background: "var(--bg-elevated)" }}
      />
    </div>
  );
}
