import { AlertTriangle, CheckCircle2, FileWarning, Info } from "lucide-react";
import { useState } from "react";
import type { AnalysisCoverageDto } from "@/types/api";
import { cn } from "@/lib/utils";

interface AnalysisCoverageBannerProps {
  coverage?: AnalysisCoverageDto;
  compact?: boolean;
}

const STATUS_META: Record<
  AnalysisCoverageDto["analysis_status"],
  {
    label: string;
    tone: string;
    icon: typeof Info;
    description: (c: AnalysisCoverageDto) => string;
  }
> = {
  NoChanges: {
    label: "No Changes",
    tone: "border-border-strong bg-surface-elevated/60 text-ink-secondary",
    icon: Info,
    description: () =>
      "No files changed between the selected base and target commits.",
  },
  NoSupportedFiles: {
    label: "No Supported Files Analyzed",
    tone: "border-rose-accent/45 bg-rose-accent/10 text-rose-100",
    icon: AlertTriangle,
    description: (c) =>
      `All ${c.unsupported_file_count} changed file(s) use unsupported languages or file types. Impact and risk metrics are marked Unavailable rather than zero.`,
  },
  Partial: {
    label: "Partial Language Coverage",
    tone: "border-amber-accent/45 bg-amber-accent/10 text-amber-100",
    icon: FileWarning,
    description: (c) =>
      `${c.analyzed_file_count} of ${c.total_changed_files} changed file(s) were analyzed; ${c.unsupported_file_count} unsupported file(s) were excluded from impact and risk analysis.`,
  },
  Complete: {
    label: "Complete Language Coverage",
    tone: "border-emerald-accent/35 bg-emerald-accent/10 text-emerald-100",
    icon: CheckCircle2,
    description: (c) =>
      `All ${c.analyzed_file_count} changed file(s) matched a supported static analyzer (${c.supported_languages.join(", ")}).`,
  },
};

export function AnalysisCoverageBanner({
  coverage,
  compact = false,
}: AnalysisCoverageBannerProps) {
  const [expanded, setExpanded] = useState(
    coverage?.analysis_status === "NoSupportedFiles",
  );

  if (!coverage) return null;

  const meta = STATUS_META[coverage.analysis_status];
  const Icon = meta.icon;

  // For Complete status in compact views, keep it ultra-lightweight.
  if (compact && coverage.analysis_status === "Complete") {
    return null;
  }

  return (
    <section
      role={
        coverage.analysis_status === "NoSupportedFiles" ||
        coverage.analysis_status === "Partial"
          ? "alert"
          : undefined
      }
      className={cn(
        "rounded-2xl border p-4 text-xs leading-relaxed",
        meta.tone,
      )}
    >
      <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex items-start gap-2.5">
          <Icon className="mt-0.5 h-4 w-4 shrink-0" />
          <div className="space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm font-semibold">{meta.label}</span>
              <span className="rounded-md border border-current/25 px-1.5 py-0.5 font-mono text-[10px]">
                {coverage.analyzed_file_count}/{coverage.total_changed_files} files analyzed
              </span>
            </div>
            <p className="opacity-90">{meta.description(coverage)}</p>
            {coverage.language_counts.length > 0 && (
              <div className="flex flex-wrap gap-1.5 pt-1">
                {coverage.language_counts.map((lc) => (
                  <span
                    key={lc.language}
                    className="rounded-md border border-current/20 bg-black/20 px-2 py-0.5 font-mono text-[10px]"
                  >
                    {lc.language}: {lc.analyzed_count} analyzed
                    {lc.unsupported_count > 0
                      ? `, ${lc.unsupported_count} unsupported`
                      : ""}
                  </span>
                ))}
              </div>
            )}
          </div>
        </div>

        {coverage.unsupported_files.length > 0 && (
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            className="shrink-0 rounded-lg border border-current/30 bg-black/20 px-2.5 py-1.5 text-[11px] font-medium hover:bg-black/30"
          >
            {expanded
              ? "Hide unsupported files"
              : `Show ${coverage.unsupported_files.length} unsupported file(s)`}
          </button>
        )}
      </div>

      {expanded && coverage.unsupported_files.length > 0 && (
        <div className="mt-3 max-h-56 overflow-y-auto rounded-xl border border-current/20 bg-black/25">
          <ul className="divide-y divide-white/10">
            {coverage.unsupported_files.map((u) => {
              const path = u.new_path || u.old_path;
              return (
                <li
                  key={`${u.status}:${u.old_path}:${u.new_path}`}
                  className="flex flex-col gap-0.5 px-3 py-2 sm:flex-row sm:items-center sm:justify-between"
                >
                  <div className="min-w-0">
                    <span className="break-all font-mono text-[11px] font-medium">
                      {path}
                    </span>
                    <span className="ml-2 rounded border border-current/20 px-1 py-0.5 font-mono text-[9px] uppercase opacity-80">
                      {u.status}
                    </span>
                  </div>
                  <span className="shrink-0 text-[10px] opacity-80">
                    {u.reason}
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </section>
  );
}
