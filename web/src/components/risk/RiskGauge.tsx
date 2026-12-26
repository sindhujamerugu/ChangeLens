import { formatRiskScore, riskCategoryTone, riskLevelTone } from "@/lib/format";
import { cn } from "@/lib/utils";
import type { RiskAssessmentDto } from "@/types/api";

interface RiskGaugeProps {
  score: number | null;
  level: RiskAssessmentDto["level"];
  category?: RiskAssessmentDto["risk_category"];
  disclaimer: string;
}

function gaugePalette(
  level: RiskAssessmentDto["level"],
  category?: RiskAssessmentDto["risk_category"],
): { stroke: string; end: string; glow: string; bg: string } {
  const key = category ?? level;
  switch (key) {
    case "LOW":
    case "Low":
      return {
        stroke: "#059669",
        end: "#0d9488",
        glow: "rgba(5, 150, 105, 0.25)",
        bg: "from-white via-white to-emerald-50/70",
      };
    case "MEDIUM":
    case "Moderate":
      return {
        stroke: "#f59e0b",
        end: "#d97706",
        glow: "rgba(217, 119, 6, 0.25)",
        bg: "from-white via-white to-amber-50/70",
      };
    case "HIGH":
    case "High":
      return {
        stroke: "#f97316",
        end: "#ea580c",
        glow: "rgba(234, 88, 12, 0.28)",
        bg: "from-white via-white to-orange-50/75",
      };
    case "CRITICAL":
    case "Critical":
      return {
        stroke: "#ef4444",
        end: "#dc2626",
        glow: "rgba(220, 38, 38, 0.3)",
        bg: "from-white via-white to-red-50/80",
      };
    default:
      return {
        stroke: "#94a3b8",
        end: "#64748b",
        glow: "rgba(100, 116, 139, 0.15)",
        bg: "from-white via-white to-slate-50",
      };
  }
}

export function RiskGauge({
  score,
  level,
  category,
  disclaimer,
}: RiskGaugeProps) {
  const palette = gaugePalette(level, category);
  const clamped = score === null ? 0 : Math.max(0, Math.min(100, score));

  const radius = 78;
  const circumference = Math.PI * radius; // semicircle
  const offset =
    score === null ? circumference : circumference * (1 - clamped / 100);
  const gradId = `cl-risk-grad-${(category ?? level).toLowerCase()}`;

  return (
    <div
      className={cn(
        "surface-card flex h-full flex-col items-center justify-center rounded-2xl bg-gradient-to-br p-6 text-center",
        palette.bg,
      )}
    >
      <div className="text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
        Overall Risk Score
      </div>

      <div className="relative mt-2 w-full max-w-[240px]">
        <svg
          viewBox="0 0 200 116"
          className="w-full overflow-visible"
          role="img"
          aria-label={`Risk score ${formatRiskScore(score)} ${category ?? level}`}
        >
          <defs>
            <linearGradient id={gradId} x1="0%" y1="0%" x2="100%" y2="0%">
              <stop offset="0%" stopColor={palette.stroke} />
              <stop offset="100%" stopColor={palette.end} />
            </linearGradient>
          </defs>

          {/* Track arc */}
          <path
            d="M 22 100 A 78 78 0 0 1 178 100"
            fill="none"
            stroke="#e8e6f3"
            strokeWidth="15"
            strokeLinecap="round"
            strokeDasharray={score === null ? "6 6" : undefined}
          />

          {/* Animated value arc */}
          {score !== null && (
            <path
              d="M 22 100 A 78 78 0 0 1 178 100"
              fill="none"
              stroke={`url(#${gradId})`}
              strokeWidth="15"
              strokeLinecap="round"
              strokeDasharray={circumference}
              strokeDashoffset={offset}
              className="cl-gauge-arc"
              style={
                {
                  "--cl-gauge-circumference": `${circumference}`,
                  "--cl-gauge-offset": `${offset}`,
                  filter: `drop-shadow(0 4px 10px ${palette.glow})`,
                } as React.CSSProperties
              }
            />
          )}
        </svg>

        <div className="pointer-events-none absolute inset-x-0 bottom-1 flex flex-col items-center gap-1.5">
          <span className="font-mono text-3xl font-bold tracking-tight text-ink">
            {formatRiskScore(score)}
          </span>
          <span
            className={cn(
              "rounded-md border px-2.5 py-0.5 text-[11px] font-bold tracking-wide",
              category ? riskCategoryTone(category) : riskLevelTone(level),
            )}
          >
            {category ?? level}
          </span>
        </div>
      </div>

      <p className="mt-4 max-w-[240px] text-[11px] leading-relaxed text-ink-muted">
        {disclaimer}
      </p>
      <p className="mt-1.5 text-[10px] font-medium text-ink-subtle">
        0–24 Low · 25–49 Medium · 50–74 High · 75–100 Critical
      </p>
    </div>
  );
}
