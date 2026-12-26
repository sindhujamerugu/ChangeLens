import { Info } from "lucide-react";
import { cn } from "@/lib/utils";
import type { RiskFactorDto } from "@/types/api";

interface CompletenessBarProps {
  dataCompletenessPct: number;
  factors: RiskFactorDto[];
}

function statusSegmentClass(status: RiskFactorDto["status"]): string {
  switch (status) {
    case "Available":
      return "bg-emerald-accent/80 border-emerald-accent";
    case "Partial":
      return "bg-amber-accent/65 border-amber-accent";
    case "Unavailable":
    default:
      return "bg-slate-accent/25 border-slate-accent/60 border-dashed";
  }
}

export function CompletenessBar({
  dataCompletenessPct,
  factors,
}: CompletenessBarProps) {
  const availableWeight = factors
    .filter((f) => f.status === "Available")
    .reduce((sum, f) => sum + f.base_weight, 0);
  const excludedWeight = factors
    .filter((f) => f.status !== "Available")
    .reduce((sum, f) => sum + f.base_weight, 0);

  return (
    <div className="surface-card flex flex-col justify-between gap-4 rounded-2xl p-6">
      <div className="space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
            Scoring Factor Completeness
          </span>
          <span className="font-mono text-2xl font-bold text-ink">
            {dataCompletenessPct}%
          </span>
        </div>

        <p className="text-xs text-ink-muted">
          Available base weight:{" "}
          <strong className="font-mono text-emerald-300">
            {availableWeight}
          </strong>{" "}
          / 100 · Excluded (Partial/Unavailable):{" "}
          <strong className="font-mono text-ink-secondary">
            {excludedWeight}
          </strong>
        </p>

        {/* Segmented weight bar */}
        <div
          className="mt-3 flex h-5 w-full overflow-hidden rounded-lg border border-border-subtle bg-canvas/80 p-0.5 gap-0.5"
          aria-label="Factor weight availability breakdown"
        >
          {factors.map((f) => (
            <div
              key={f.kind}
              style={{ width: `${f.base_weight}%` }}
              title={`${f.kind}: ${f.status} (base weight ${f.base_weight})`}
              className={cn(
                "h-full rounded-sm border transition-all",
                statusSegmentClass(f.status),
              )}
            />
          ))}
        </div>

        <div className="flex flex-wrap gap-x-4 gap-y-1.5 pt-1 text-[11px] text-ink-muted">
          {factors.map((f) => (
            <span key={f.kind} className="inline-flex items-center gap-1.5">
              <span
                className={cn(
                  "h-2 w-2 rounded-xs border",
                  statusSegmentClass(f.status),
                )}
              />
              <span className="font-mono text-[10px]">
                {f.kind} ({f.base_weight}%) · {f.status}
              </span>
            </span>
          ))}
        </div>
      </div>

      {/* Mandatory completeness interpretation guard */}
      <div className="flex items-start gap-2 rounded-xl border border-cyan-accent/25 bg-cyan-accent/5 p-3 text-[11px] leading-relaxed text-cyan-100">
        <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-cyan-accent" />
        <span>
          <strong>What this means:</strong>{" "}
          <code className="font-mono">data_completeness_pct</code> measures only
          whether the four scoring factors had complete evidence. It does{" "}
          <strong>NOT</strong> measure the percentage of repository code
          analyzed or dependency-resolution coverage.
        </span>
      </div>
    </div>
  );
}
