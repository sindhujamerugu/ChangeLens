import {
  GitCompareArrows,
  GitGraph,
  Loader2,
  ShieldAlert,
  Square,
} from "lucide-react";
import type { AnalyzeApiRequest } from "@/types/api";

interface AnalyzingOverlayProps {
  request: Required<AnalyzeApiRequest>;
  onCancel: () => void;
}

export function AnalyzingOverlay({ request, onCancel }: AnalyzingOverlayProps) {
  const stages = [
    {
      label: "Git diff & changed Rust functions",
      detail: `${request.base_ref} → ${request.target_ref}`,
      icon: GitCompareArrows,
      enabled: true,
    },
    {
      label: "Dependency graph & reverse BFS impact",
      detail: request.include_graph
        ? "Enabled (target commit snapshot)"
        : "Skipped (include_graph = false)",
      icon: GitGraph,
      enabled: request.include_graph,
    },
    {
      label: "Churn, test presence & risk assessment",
      detail:
        request.include_graph && request.include_risk
          ? "Enabled (90-day committed history)"
          : "Skipped",
      icon: ShieldAlert,
      enabled: request.include_graph && request.include_risk,
    },
  ];

  return (
    <div
      className="surface-card relative overflow-hidden rounded-2xl border-violet-300/70 bg-gradient-to-br from-indigo-50/70 via-white to-cyan-50/50 p-6"
      role="status"
      aria-live="polite"
    >
      <div
        className="cl-shimmer pointer-events-none absolute inset-x-0 top-0 h-1"
        aria-hidden="true"
      />
      <div
        className="pointer-events-none absolute -right-16 -top-16 h-48 w-48 rounded-full bg-violet-400/15 blur-3xl"
        aria-hidden="true"
      />

      <div className="relative z-10 flex flex-col gap-5 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex items-start gap-3">
          <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-indigo-200 bg-gradient-to-br from-indigo-100 to-violet-100">
            <Loader2 className="h-5 w-5 animate-spin text-indigo-700" />
          </div>
          <div className="space-y-1">
            <h3 className="text-sm font-semibold text-ink">
              Waiting for POST /api/analyze response…
            </h3>
            <p className="font-mono text-xs text-ink-muted">
              {request.repo_path}
            </p>
            <p className="text-xs text-ink-subtle">
              The backend runs synchronously per request and does not stream
              intermediate percentages.
            </p>
          </div>
        </div>

        <button
          type="button"
          onClick={onCancel}
          className="inline-flex shrink-0 items-center justify-center gap-2 rounded-xl border border-rose-accent/35 bg-rose-accent/10 px-3.5 py-2 text-xs font-semibold text-red-800 transition-colors hover:bg-rose-accent/20"
        >
          <Square className="h-3 w-3 fill-current" />
          Cancel Request
        </button>
      </div>

      <div className="relative z-10 mt-5 grid gap-3 md:grid-cols-3">
        {stages.map(({ label, detail, icon: Icon, enabled }) => (
          <div
            key={label}
            className={
              enabled
                ? "rounded-xl border border-border-subtle bg-canvas/70 p-3"
                : "rounded-xl border border-border-subtle/50 bg-canvas/35 p-3 opacity-55"
            }
          >
            <div className="flex items-center gap-2 text-xs font-medium text-ink">
              <Icon
                className={
                  enabled
                    ? "h-3.5 w-3.5 text-teal-600"
                    : "h-3.5 w-3.5 text-ink-subtle"
                }
              />
              <span>{label}</span>
            </div>
            <p className="mt-1 truncate font-mono text-[11px] text-ink-muted">
              {detail}
            </p>
          </div>
        ))}
      </div>
    </div>
  );
}
