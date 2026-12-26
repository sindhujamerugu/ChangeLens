import {
  ArrowRight,
  Clock,
  FolderOpen,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { Link, useNavigate } from "react-router-dom";
import { AnalyzingOverlay } from "@/components/shared/AnalyzingOverlay";
import { ErrorPanel } from "@/components/shared/ErrorPanel";
import { useWorkspace } from "@/context/WorkspaceContext";
import { useAnalyze } from "@/hooks/useAnalyze";
import {
  formatCompleteness,
  formatNullableCount,
  formatRiskScore,
  formatTimestamp,
  riskLevelTone,
} from "@/lib/format";
import { cn } from "@/lib/utils";

export function HistoryPage() {
  const navigate = useNavigate();
  const { history, openHistoryEntry, deleteHistory, clearHistory } =
    useWorkspace();
  const { run, cancel, resetError, isPending, error, activeRequest } =
    useAnalyze({ navigateOnSuccess: true });

  return (
    <div className="space-y-6">
      <div className="hero-brand-card rounded-2xl p-6">
        <div className="relative z-10 flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <span className="inline-flex items-center gap-1.5 rounded-full border border-white/20 bg-white/10 px-2.5 py-0.5 text-[10.5px] font-semibold uppercase tracking-wider text-white/90">
              <Clock className="h-3 w-3 text-cyan-200" />
              Analysis Archive
            </span>
            <h2 className="pt-1 text-xl font-bold tracking-tight text-white sm:text-2xl">
              Recent Analysis History
            </h2>
            <p className="text-sm text-indigo-100/90">
              Persisted locally in your browser with automatic size safeguards.
            </p>
          </div>

          {history.length > 0 && (
            <button
              type="button"
              disabled={isPending}
              onClick={clearHistory}
              className="inline-flex items-center gap-1.5 rounded-xl border border-white/25 bg-white/12 px-3.5 py-2 text-xs font-semibold text-white backdrop-blur-xs transition-colors hover:bg-red-500/80 hover:border-red-300/60 disabled:opacity-50"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Clear History
            </button>
          )}
        </div>
      </div>

      {isPending && activeRequest && (
        <AnalyzingOverlay request={activeRequest} onCancel={cancel} />
      )}

      {!isPending && error && (
        <ErrorPanel error={error} onDismiss={resetError} />
      )}

      {history.length === 0 ? (
        <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
          <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-indigo-200 bg-gradient-to-br from-indigo-50 to-violet-50 text-indigo-700">
            <Clock className="h-6 w-6" />
          </div>
          <div className="space-y-1.5">
            <h3 className="text-base font-semibold text-ink">
              No analyses recorded yet
            </h3>
            <p className="max-w-lg text-sm text-ink-muted">
              Completed runs from the Workspace are saved here so you can reload
              snapshots or re-run comparisons in one click.
            </p>
          </div>
          <Link
            to="/workspace"
            className="cta-gradient inline-flex items-center gap-2 rounded-xl px-4 py-2 text-xs font-semibold text-white"
          >
            Go to Workspace
            <ArrowRight className="h-3.5 w-3.5" />
          </Link>
        </div>
      ) : (
        <div className="space-y-3">
          {history.map((entry) => {
            const s = entry.summary;
            return (
              <div
                key={entry.id}
                className="surface-card card-interactive flex flex-col gap-4 rounded-2xl border-l-4 border-l-indigo-500 p-5 lg:flex-row lg:items-center lg:justify-between"
              >
                <div className="min-w-0 space-y-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate font-mono text-sm font-semibold text-ink">
                      {entry.request.repo_path}
                    </span>
                    <span className="rounded-md border border-teal-200 bg-teal-50 px-2 py-0.5 font-mono text-[11px] font-medium text-teal-800">
                      {entry.request.base_ref} → {entry.request.target_ref}
                    </span>
                    {!entry.request.include_graph && (
                      <span className="rounded-md border border-slate-accent/30 bg-slate-accent/15 px-2 py-0.5 text-[10px] font-medium text-ink-muted">
                        Phase 1 only
                      </span>
                    )}
                    {entry.request.include_graph &&
                      !entry.request.include_risk && (
                        <span className="rounded-md border border-slate-accent/30 bg-slate-accent/15 px-2 py-0.5 text-[10px] font-medium text-ink-muted">
                          No risk
                        </span>
                      )}
                  </div>

                  <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs text-ink-muted">
                    <span>{formatTimestamp(entry.createdAt)}</span>
                    <span>
                      Changed:{" "}
                      <strong className="font-mono text-ink">
                        {s.changedFileCount}
                      </strong>{" "}
                      file(s),{" "}
                      <strong className="font-mono text-ink">
                        {s.changedFunctionCount}
                      </strong>{" "}
                      fn(s)
                    </span>
                    <span>
                      Direct:{" "}
                      <strong className="font-mono text-sky-700">
                        {formatNullableCount(s.directImpactCount)}
                      </strong>
                    </span>
                    <span>
                      Indirect:{" "}
                      <strong className="font-mono text-blue-700">
                        {formatNullableCount(s.indirectImpactCount)}
                      </strong>
                    </span>
                    <span>
                      Unresolved:{" "}
                      <strong className="font-mono text-amber-700">
                        {formatNullableCount(s.unresolvedCallCount)}
                      </strong>
                    </span>
                    <span>
                      Risk:{" "}
                      <span
                        className={cn(
                          "inline-flex items-center rounded-md border px-1.5 py-0.5 font-mono text-[11px]",
                          riskLevelTone(s.riskLevel),
                        )}
                      >
                        {s.riskLevel === null
                          ? "N/A"
                          : s.riskScore === null
                            ? s.riskLevel
                            : `${formatRiskScore(s.riskScore)} ${s.riskLevel}`}
                      </span>
                    </span>
                    <span>
                      Completeness:{" "}
                      <strong className="font-mono text-ink">
                        {formatCompleteness(s.dataCompletenessPct)}
                      </strong>
                    </span>
                  </div>

                  {entry.responseOmittedForSize && (
                    <p className="text-[11px] text-amber-800/80">
                      Summary saved only (full response omitted to stay within
                      localStorage limits). Use Re-run to load live results.
                    </p>
                  )}
                </div>

                <div className="flex shrink-0 flex-wrap items-center gap-2">
                  {entry.response && (
                    <button
                      type="button"
                      disabled={isPending}
                      onClick={() => {
                        if (openHistoryEntry(entry)) {
                          navigate("/results");
                        }
                      }}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-cyan-accent/35 bg-cyan-accent/10 px-3 py-1.5 text-xs font-medium text-sky-800 transition-colors hover:bg-cyan-accent/20 disabled:opacity-50"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      Open Results
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={isPending}
                    onClick={() => void run(entry.request, entry.github)}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-border-strong bg-surface-elevated px-3 py-1.5 text-xs font-medium text-ink-secondary transition-colors hover:border-violet-accent/40 hover:text-ink disabled:opacity-50"
                  >
                    <RotateCcw className="h-3.5 w-3.5" />
                    Re-run
                  </button>
                  <button
                    type="button"
                    disabled={isPending}
                    onClick={() => deleteHistory(entry.id)}
                    className="rounded-lg border border-border-subtle p-1.5 text-ink-subtle transition-colors hover:border-rose-accent/40 hover:text-red-700 disabled:opacity-50"
                    aria-label="Delete history entry"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
