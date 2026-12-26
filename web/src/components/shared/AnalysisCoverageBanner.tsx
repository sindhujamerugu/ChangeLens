import { AlertTriangle, CheckCircle2, FileWarning, Info } from "lucide-react";
import { useState } from "react";
import { formatUnsupportedExtensions } from "@/lib/format";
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
    tone: "border-zinc-200 bg-zinc-50 text-zinc-700",
    icon: Info,
    description: () =>
      "No files changed between the selected base and target commits.",
  },
  NoSupportedFiles: {
    label: "No Supported Files Analyzed",
    tone: "border-red-200 bg-red-50 text-red-900",
    icon: AlertTriangle,
    description: (c) => {
      const exts = formatUnsupportedExtensions(c);
      return `All ${c.total_changed_files} changed file(s) use unsupported languages or file types${exts ? ` (${exts})` : ""}. No supported source code was available for analysis — impact metrics are marked Unavailable rather than zero, Risk remains UNKNOWN, and completeness remains 0%.`;
    },
  },
  Partial: {
    label: "Partial Language Coverage",
    tone: "border-amber-200 bg-amber-50 text-amber-900",
    icon: FileWarning,
    description: (c) =>
      `${c.analyzed_file_count} of ${c.total_changed_files} changed file(s) were analyzed; ${c.unsupported_file_count} unsupported file(s) were excluded from impact and risk analysis.`,
  },
  Complete: {
    label: "Complete Language Coverage",
    tone: "border-emerald-200 bg-emerald-50 text-emerald-900",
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
  const diagnostics = coverage.diagnostics ?? [];

  if (
    compact &&
    coverage.analysis_status === "Complete" &&
    diagnostics.length === 0
  ) {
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
        "rounded-xl border p-4 text-xs leading-relaxed",
        meta.tone,
      )}
    >
      <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex items-start gap-2.5">
          <Icon className="mt-0.5 h-4 w-4 shrink-0" />
          <div className="space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm font-semibold">{meta.label}</span>
              <span className="rounded border border-current/25 bg-white/60 px-1.5 py-0.5 font-mono text-[10px]">
                {coverage.analyzed_file_count}/{coverage.total_changed_files}{" "}
                files analyzed
              </span>
            </div>
            <p>{meta.description(coverage)}</p>
            {coverage.language_counts.length > 0 && (
              <div className="flex flex-wrap gap-1.5 pt-1">
                {coverage.language_counts.map((lc) => (
                  <span
                    key={lc.language}
                    className="rounded border border-current/20 bg-white/70 px-2 py-0.5 font-mono text-[10px]"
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
            className="shrink-0 rounded-lg border border-current/25 bg-white px-2.5 py-1.5 text-[11px] font-medium hover:bg-zinc-50"
          >
            {expanded
              ? "Hide unsupported files"
              : `Show ${coverage.unsupported_files.length} unsupported file(s)`}
          </button>
        )}
      </div>

      {expanded && coverage.unsupported_files.length > 0 && (
        <div className="mt-3 max-h-56 overflow-y-auto rounded-lg border border-current/20 bg-white/80">
          <ul className="divide-y divide-zinc-200">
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
                    <span className="ml-2 rounded border border-zinc-300 bg-zinc-50 px-1 py-0.5 font-mono text-[9px] uppercase text-zinc-600">
                      {u.status}
                    </span>
                  </div>
                  <span className="shrink-0 text-[10px] text-zinc-600">
                    {u.reason}
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {diagnostics.length > 0 && (
        <div className="mt-3 rounded-lg border border-amber-300 bg-white/85 p-3 text-amber-900">
          <p className="mb-1.5 text-[11px] font-semibold uppercase tracking-wider text-amber-800">
            Analysis Diagnostics ({diagnostics.length})
          </p>
          <ul className="max-h-40 space-y-1 overflow-y-auto text-[11px]">
            {diagnostics.map((d, idx) => (
              <li
                key={`${d.file}:${d.stage}:${d.category}:${idx}`}
                className="flex flex-col gap-0.5 sm:flex-row sm:items-center sm:justify-between"
              >
                <span className="break-all font-mono font-medium">
                  {d.file}{" "}
                  <span className="rounded border border-amber-300 bg-amber-50 px-1 py-0.5 text-[9px] uppercase text-amber-800">
                    {d.category}
                  </span>
                </span>
                <span className="text-[10px] text-amber-800">{d.message}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
