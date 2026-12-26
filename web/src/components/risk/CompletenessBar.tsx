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
      return "bg-emerald-500 border-emerald-600";
    case "Partial":
      return "bg-amber-400 border-amber-500";
    case "Unavailable":
    default:
      return "bg-zinc-200 border-zinc-300 border-dashed";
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
    <div className="surface-card flex h-full flex-col justify-between gap-4 rounded-xl p-5">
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
          <strong className="font-mono text-emerald-700">
            {availableWeight}
          </strong>{" "}
          / 100 · Excluded (Partial/Unavailable):{" "}
          <strong className="font-mono text-ink-secondary">
            {excludedWeight}
          </strong>
        </p>

        <div
          className="mt-3 flex h-4 w-full gap-0.5 overflow-hidden rounded-md border border-border-subtle bg-canvas p-0.5"
          aria-label="Factor weight availability breakdown"
        >
          {factors.map((f) => (
            <div
              key={f.kind}
              style={{ width: `${f.base_weight}%` }}
              title={`${f.kind}: ${f.status} (base weight ${f.base_weight})`}
              className={cn(
                "h-full rounded-[3px] border transition-all",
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
                  "h-2 w-2 rounded-[2px] border",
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

      <div className="flex items-start gap-2 rounded-xl border border-indigo-200 bg-gradient-to-r from-indigo-50/80 to-violet-50/60 p-3 text-[11px] leading-relaxed text-indigo-950">
        <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-indigo-600" />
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
