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
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-lg font-semibold text-ink sm:text-xl">
            Recent Analysis History
          </h2>
          <p className="mt-1 text-sm text-ink-muted">
            Persisted locally in your browser with automatic size safeguards.
          </p>
        </div>

        {history.length > 0 && (
          <button
            type="button"
            disabled={isPending}
            onClick={clearHistory}
            className="inline-flex items-center gap-1.5 rounded-xl border border-border-strong bg-surface-elevated/70 px-3.5 py-2 text-xs font-medium text-ink-secondary transition-colors hover:border-rose-accent/40 hover:text-rose-200 disabled:opacity-50"
          >
            <Trash2 className="h-3.5 w-3.5" />
            Clear History
          </button>
        )}
      </div>

      {isPending && activeRequest && (
        <AnalyzingOverlay request={activeRequest} onCancel={cancel} />
      )}

      {!isPending && error && (
        <ErrorPanel error={error} onDismiss={resetError} />
      )}

      {history.length === 0 ? (
        <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
          <Clock className="h-7 w-7 text-ink-subtle" />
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
                className="surface-card flex flex-col gap-4 rounded-2xl p-5 lg:flex-row lg:items-center lg:justify-between"
              >
                <div className="min-w-0 space-y-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate font-mono text-sm font-medium text-ink">
                      {entry.request.repo_path}
                    </span>
                    <span className="rounded-md border border-border-subtle bg-canvas px-2 py-0.5 font-mono text-[11px] text-cyan-300">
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
                      <strong className="font-mono text-cyan-300">
                        {formatNullableCount(s.directImpactCount)}
                      </strong>
                    </span>
                    <span>
                      Indirect:{" "}
                      <strong className="font-mono text-blue-300">
                        {formatNullableCount(s.indirectImpactCount)}
                      </strong>
                    </span>
                    <span>
                      Unresolved:{" "}
                      <strong className="font-mono text-amber-300">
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
                    <p className="text-[11px] text-amber-200/80">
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
                      className="inline-flex items-center gap-1.5 rounded-lg border border-cyan-accent/35 bg-cyan-accent/10 px-3 py-1.5 text-xs font-medium text-cyan-200 transition-colors hover:bg-cyan-accent/20 disabled:opacity-50"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      Open Results
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={isPending}
                    onClick={() => void run(entry.request)}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-border-strong bg-surface-elevated px-3 py-1.5 text-xs font-medium text-ink-secondary transition-colors hover:border-violet-accent/40 hover:text-ink disabled:opacity-50"
                  >
                    <RotateCcw className="h-3.5 w-3.5" />
                    Re-run
                  </button>
                  <button
                    type="button"
                    disabled={isPending}
                    onClick={() => deleteHistory(entry.id)}
                    className="rounded-lg border border-border-subtle p-1.5 text-ink-subtle transition-colors hover:border-rose-accent/40 hover:text-rose-300 disabled:opacity-50"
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
