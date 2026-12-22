import { chartPoints, linePath } from "../trends";
import type { DailySummary } from "../types";

const W = 600;
const H = 140;

interface Props {
  days: DailySummary[];
  pick: (d: DailySummary) => number;
  unit: string;
  color: string;
  bounds?: { min?: number; max?: number };
  decimals?: number;
}

/** Minimal dependency-free SVG line chart over a daily series. */
export function TrendChart({ days, pick, unit, color, bounds, decimals = 0 }: Props) {
  if (days.length === 0) {
    return (
      <p className="text-sm" style={{ color: "var(--text-muted)" }}>
        No runs in this range yet. Finish a Practice or Drill round to start
        your trend.
      </p>
    );
  }
  const { points, min, max } = chartPoints(days, pick, W, H, bounds);
  const fmt = (v: number) => v.toFixed(decimals);
  return (
    <div>
      <svg
        viewBox={`-40 -8 ${W + 48} ${H + 36}`}
        className="w-full"
        role="img"
        aria-label={`${unit} trend`}
      >
        {[min, (min + max) / 2, max].map((v) => {
          const y = H - ((v - min) / (max - min)) * H;
          return (
            <g key={v}>
              <line x1={0} x2={W} y1={y} y2={y} stroke="rgba(148,163,184,0.15)" />
              <text x={-6} y={y + 4} textAnchor="end" fontSize={11} fill="#94a3b8">
                {Math.round(v)}
              </text>
            </g>
          );
        })}
        <path d={linePath(points)} fill="none" stroke={color} strokeWidth={2} />
        {points.map((p) => (
          <circle key={p.label} cx={p.x} cy={p.y} r={3.5} fill={color}>
            <title>{`${p.label}: ${fmt(p.value)} ${unit}`}</title>
          </circle>
        ))}
        <text x={0} y={H + 20} fontSize={11} fill="#94a3b8">
          {points[0].label}
        </text>
        {points.length > 1 && (
          <text x={W} y={H + 20} fontSize={11} fill="#94a3b8" textAnchor="end">
            {points[points.length - 1].label}
          </text>
        )}
      </svg>
    </div>
  );
}
