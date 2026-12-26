import { Cell, Pie, PieChart, ResponsiveContainer } from "recharts";
import { formatRiskScore, riskLevelTone } from "@/lib/format";
import { cn } from "@/lib/utils";
import type { RiskAssessmentDto } from "@/types/api";

interface RiskGaugeProps {
  score: number | null;
  level: RiskAssessmentDto["level"];
  disclaimer: string;
}

function gaugeColor(level: RiskAssessmentDto["level"]): string {
  switch (level) {
    case "Low":
      return "#10b981";
    case "Moderate":
      return "#f59e0b";
    case "High":
    case "Critical":
      return "#f43f5e";
    case "Unknown":
    default:
      return "#64748b";
  }
}

export function RiskGauge({ score, level, disclaimer }: RiskGaugeProps) {
  const accent = gaugeColor(level);
  const clamped = score === null ? 0 : Math.max(0, Math.min(100, score));
  const chartData =
    score === null
      ? [{ name: "unknown", value: 100 }]
      : [
          { name: "score", value: clamped },
          { name: "remaining", value: 100 - clamped },
        ];

  return (
    <div className="surface-card flex flex-col items-center rounded-2xl p-6 text-center">
      <div className="text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
        Review-Priority Score
      </div>

      <div className="relative mt-2 h-44 w-full max-w-[240px]">
        <ResponsiveContainer width="100%" height="100%">
          <PieChart>
            <Pie
              data={chartData}
              dataKey="value"
              cx="50%"
              cy="72%"
              startAngle={180}
              endAngle={0}
              innerRadius={64}
              outerRadius={84}
              stroke="none"
              isAnimationActive={false}
            >
              {score === null ? (
                <Cell
                  fill="rgba(100, 116, 139, 0.25)"
                  stroke="#64748b"
                  strokeDasharray="4 4"
                  strokeWidth={1.5}
                />
              ) : (
                <>
                  <Cell fill={accent} />
                  <Cell fill="rgba(148, 163, 184, 0.14)" />
                </>
              )}
            </Pie>
          </PieChart>
        </ResponsiveContainer>

        <div className="pointer-events-none absolute inset-x-0 bottom-5 flex flex-col items-center gap-1.5">
          <span className="font-mono text-2xl font-bold text-ink">
            {formatRiskScore(score)}
          </span>
          <span
            className={cn(
              "rounded-md border px-2 py-0.5 text-xs font-semibold",
              riskLevelTone(level),
            )}
          >
            {level}
          </span>
        </div>
      </div>

      <p className="mt-2 max-w-[240px] text-[11px] leading-relaxed text-ink-muted">
        {disclaimer}
      </p>
      <p className="mt-1 text-[10px] text-ink-subtle">
        Bands: 0–24 Low · 25–49 Moderate · 50–74 High · 75–100 Critical
      </p>
    </div>
  );
}
