import {
  ArrowRight,
  CheckCircle2,
  Clock,
  FolderGit2,
  GitGraph,
  ShieldAlert,
  WifiOff,
} from "lucide-react";
import { Link, useNavigate } from "react-router-dom";
import { useWorkspace } from "@/context/WorkspaceContext";
import { useHealth } from "@/hooks/useHealth";
import {
  formatCompleteness,
  formatNullableCount,
  formatRiskScore,
  formatTimestamp,
  riskLevelTone,
} from "@/lib/format";
import { cn } from "@/lib/utils";

export function DashboardPage() {
  const navigate = useNavigate();
  const { data: health, isLoading, isError } = useHealth();
  const { history, recentRepos, updateForm, openHistoryEntry } = useWorkspace();
  const latest = history[0] ?? null;

  return (
    <div className="space-y-6">
      {/* Hero section */}
      <section className="surface-card relative overflow-hidden rounded-2xl p-6 sm:p-8 lg:p-10">
        <div
          className="pointer-events-none absolute -right-24 -top-24 h-72 w-72 rounded-full bg-violet-accent/20 blur-3xl"
          aria-hidden="true"
        />
        <div
          className="pointer-events-none absolute -bottom-24 left-1/3 h-64 w-64 rounded-full bg-cyan-accent/15 blur-3xl"
          aria-hidden="true"
        />

        <div className="relative z-10 max-w-3xl space-y-5">
          <h2 className="text-2xl font-bold tracking-tight text-ink sm:text-4xl">
            Explainable Rust{" "}
            <span className="bg-gradient-to-r from-violet-accent via-blue-accent to-cyan-accent bg-clip-text text-transparent">
              Change-Impact
            </span>{" "}
            Intelligence
          </h2>

          <p className="max-w-2xl text-sm leading-relaxed text-ink-muted sm:text-base">
            Compare Git commits, trace verified caller-to-callee dependencies
            with exact source coordinates, and review explainable risk signals.
            Unavailable evidence is always shown honestly—never turned into
            zero.
          </p>

          <div className="flex flex-wrap items-center gap-3 pt-1">
            <Link
              to="/workspace"
              className="cta-gradient inline-flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-semibold text-white transition-all"
            >
              Start Analysis
              <ArrowRight className="h-4 w-4" />
            </Link>
            <Link
              to="/history"
              className="inline-flex items-center gap-2 rounded-xl border border-border-strong bg-surface-elevated/70 px-4 py-2.5 text-sm font-medium text-ink-secondary transition-colors hover:border-cyan-accent/40 hover:text-ink"
            >
              <Clock className="h-4 w-4 text-cyan-accent" />
              History ({history.length})
            </Link>
          </div>
        </div>
      </section>

      {/* Live status & latest run */}
      <div className="grid gap-4 md:grid-cols-3">
        <div className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex items-center justify-between">
            <span className="text-xs font-semibold uppercase tracking-wider text-ink-subtle">
              Backend Status
            </span>
            {isError ? (
              <WifiOff className="h-4 w-4 text-rose-accent" />
            ) : (
              <CheckCircle2
                className={
                  isLoading
                    ? "h-4 w-4 text-ink-subtle"
                    : "h-4 w-4 text-emerald-accent"
                }
              />
            )}
          </div>

          {isLoading ? (
            <p className="text-sm text-ink-muted">Connecting to GET /health…</p>
          ) : isError || !health ? (
            <div className="space-y-2">
              <p className="text-lg font-semibold text-rose-300">
                Server Offline
              </p>
              <p className="text-xs text-ink-muted">
                Start the Axum API server locally:
              </p>
              <code className="block rounded-lg border border-border-subtle bg-canvas px-3 py-2 font-mono text-[11px] text-cyan-300">
                cargo run --bin changelens-server
              </code>
            </div>
          ) : (
            <div className="space-y-1.5">
              <p className="text-lg font-semibold text-ink">
                Connected{" "}
                <span className="font-mono text-sm font-normal text-emerald-300">
                  v{health.version}
                </span>
              </p>
              <p className="text-xs text-ink-muted">
                Live health check succeeded via{" "}
                <span className="font-mono text-ink-secondary">GET /health</span>
                .
              </p>
            </div>
          )}
        </div>

        <div className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex items-center justify-between">
            <span className="text-xs font-semibold uppercase tracking-wider text-ink-subtle">
              Latest Impact Run
            </span>
            <GitGraph className="h-4 w-4 text-cyan-accent" />
          </div>
          {latest ? (
            <div className="space-y-1.5">
              <p className="truncate font-mono text-sm font-semibold text-ink">
                {latest.request.base_ref} → {latest.request.target_ref}
              </p>
              <p className="text-xs text-ink-muted">
                {latest.summary.changedFunctionCount} changed fn ·{" "}
                {formatNullableCount(latest.summary.directImpactCount)} direct ·{" "}
                {formatNullableCount(latest.summary.indirectImpactCount)}{" "}
                indirect
              </p>
              {latest.response && (
                <button
                  type="button"
                  onClick={() => {
                    if (openHistoryEntry(latest)) {
                      navigate("/results");
                    }
                  }}
                  className="pt-1 text-xs font-medium text-cyan-300 hover:text-cyan-200"
                >
                  Open snapshot →
                </button>
              )}
            </div>
          ) : (
            <div className="space-y-1.5">
              <p className="text-lg font-semibold text-ink">No Runs Yet</p>
              <p className="text-xs leading-relaxed text-ink-muted">
                Open the Workspace to connect GitHub or load a public GitHub
                repository URL and automatically analyze its latest two commits.
              </p>
            </div>
          )}
        </div>

        <div className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex items-center justify-between">
            <span className="text-xs font-semibold uppercase tracking-wider text-ink-subtle">
              Latest Risk Score
            </span>
            <ShieldAlert className="h-4 w-4 text-amber-accent" />
          </div>
          {latest && latest.summary.riskLevel !== null ? (
            <div className="space-y-1.5">
              <div className="flex items-center gap-2">
                <span className="font-mono text-lg font-bold text-ink">
                  {formatRiskScore(latest.summary.riskScore)}
                </span>
                <span
                  className={cn(
                    "rounded border px-1.5 py-0.5 text-[11px] font-medium",
                    riskLevelTone(latest.summary.riskLevel),
                  )}
                >
                  {latest.summary.riskLevel}
                </span>
              </div>
              <p className="text-xs text-ink-muted">
                Data completeness:{" "}
                <span className="font-mono text-ink-secondary">
                  {formatCompleteness(latest.summary.dataCompletenessPct)}
                </span>
              </p>
              <p className="text-[11px] text-ink-subtle">
                {formatTimestamp(latest.createdAt)}
              </p>
              {latest.response && (
                <button
                  type="button"
                  onClick={() => {
                    if (openHistoryEntry(latest)) {
                      navigate("/risk");
                    }
                  }}
                  className="pt-1 text-xs font-medium text-amber-300 hover:text-amber-200"
                >
                  Open risk report →
                </button>
              )}
            </div>
          ) : (
            <div className="space-y-1.5">
              <p className="text-lg font-semibold text-ink">
                {latest ? "Skipped" : "Pending Run"}
              </p>
              <p className="text-xs leading-relaxed text-ink-muted">
                Scores are rendered only from live backend responses; missing
                evidence stays{" "}
                <span className="font-mono text-ink-secondary">
                  Unavailable
                </span>
                .
              </p>
            </div>
          )}
        </div>
      </div>

      {/* Recent repositories quick launch */}
      <section className="surface-card rounded-2xl p-5">
        <div className="mb-3 flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-sm font-semibold text-ink">
            <FolderGit2 className="h-4 w-4 text-violet-accent" />
            Recent Repositories
          </div>
          <Link
            to="/workspace"
            className="text-xs font-medium text-cyan-300 hover:text-cyan-200"
          >
            Open Workspace →
          </Link>
        </div>

        {recentRepos.filter((r) => r.path.startsWith("https://github.com/"))
          .length === 0 ? (
          <p className="text-xs text-ink-muted">
            No recent GitHub repositories yet. Repositories are remembered
            automatically after a successful analysis.
          </p>
        ) : (
          <div className="flex flex-wrap gap-2">
            {recentRepos
              .filter((r) => r.path.startsWith("https://github.com/"))
              .map((repo) => (
                <button
                  key={repo.path}
                  type="button"
                  onClick={() => {
                    updateForm({ repo_path: repo.path });
                    navigate("/workspace");
                  }}
                  className="rounded-lg border border-border-subtle bg-canvas/70 px-3 py-1.5 font-mono text-xs text-ink-secondary transition-colors hover:border-violet-accent/45 hover:text-ink"
                  title={`Last analyzed ${formatTimestamp(repo.lastUsedAt)}`}
                >
                  {repo.path.replace("https://github.com/", "")}
                </button>
              ))}
          </div>
        )}
      </section>
    </div>
  );
}
