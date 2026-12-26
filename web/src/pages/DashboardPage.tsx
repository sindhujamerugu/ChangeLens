import {
  Activity,
  ArrowRight,
  Clock,
  FolderGit2,
  Gauge,
  GitCommitHorizontal,
  GitGraph,
  Layers,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
} from "lucide-react";
import { Link, useNavigate } from "react-router-dom";
import { AnalysisCoverageBanner } from "@/components/shared/AnalysisCoverageBanner";
import { AnimatedBar } from "@/components/shared/AnimatedBar";
import { AnimatedNumber } from "@/components/shared/AnimatedNumber";
import { useWorkspace } from "@/context/WorkspaceContext";
import {
  confidenceBandTone,
  formatNullableCount,
  formatRiskScore,
  formatTimestamp,
  formatUnsupportedExtensions,
  riskCategoryTone,
  riskLevelTone,
} from "@/lib/format";
import { cn } from "@/lib/utils";

export function DashboardPage() {
  const navigate = useNavigate();
  const { activeResult, history, recentRepos, updateForm, openHistoryEntry } =
    useWorkspace();
  const latestHistory = history[0] ?? null;
  const current = activeResult ?? latestHistory?.response ?? null;

  const repoDisplay = current
    ? current.metadata.repo_path.replace(/^https:\/\/github\.com\//i, "")
    : latestHistory
      ? latestHistory.request.repo_path.replace(/^https:\/\/github\.com\//i, "")
      : null;

  const ra = current?.risk_assessment ?? null;
  const v2Score =
    ra?.intelligence_score !== undefined
      ? ra.intelligence_score
      : (ra?.score ?? null);
  const v2Category = ra?.risk_category ?? null;
  const conf = ra?.confidence ?? null;
  const rm = current?.graph_stats?.resolution_metrics ?? null;
  const cov = current?.analysis_coverage ?? null;

  const recentGitHub = recentRepos.filter((r) =>
    r.path.startsWith("https://github.com/"),
  );

  return (
    <div className="space-y-6">
      {/* Distinctive brand hero banner */}
      <section className="hero-brand-card relative overflow-hidden rounded-2xl p-6 text-white sm:p-8">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -right-16 -top-16 h-64 w-64 rounded-full bg-cyan-400/25 blur-3xl"
        />
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -bottom-20 left-1/3 h-56 w-56 rounded-full bg-violet-400/25 blur-3xl"
        />

        <div className="relative z-10 flex flex-col gap-5 lg:flex-row lg:items-center lg:justify-between">
          <div className="max-w-2xl space-y-2.5">
            <div className="inline-flex items-center gap-1.5 rounded-full bg-white/15 px-3 py-1 text-[11px] font-medium text-indigo-50 ring-1 ring-white/20 backdrop-blur-sm">
              <Sparkles className="h-3 w-3 text-cyan-200" />
              Rust · JavaScript · JSX · TypeScript · TSX
            </div>
            <h2 className="text-2xl font-bold tracking-tight sm:text-3xl">
              Change-Impact &amp; Risk Intelligence
            </h2>
            <p className="text-sm leading-relaxed text-indigo-100/90">
              Inspect verified caller-to-callee dependency graphs, separate
              heuristic risk from analysis confidence, and uncover blind spots
              before merging.
            </p>
          </div>

          <div className="flex shrink-0 flex-wrap items-center gap-2.5">
            <Link
              to="/workspace"
              className="inline-flex items-center gap-2 rounded-xl bg-white px-5 py-2.5 text-sm font-semibold text-[#3730a3] shadow-lg shadow-indigo-950/20 transition-all hover:-translate-y-0.5 hover:bg-indigo-50 active:scale-[0.98]"
            >
              Analyze Repository
              <ArrowRight className="h-4 w-4" />
            </Link>
            <Link
              to="/history"
              className="inline-flex items-center gap-2 rounded-xl bg-white/12 px-4 py-2.5 text-sm font-medium text-white ring-1 ring-white/25 backdrop-blur-sm transition-colors hover:bg-white/20"
            >
              <Clock className="h-4 w-4" />
              History ({history.length})
            </Link>
          </div>
        </div>
      </section>

      {current ? (
        <>
          {/* Active Repository Context Bar */}
          <section className="surface-card cl-stagger-1 flex flex-col gap-3 rounded-2xl border-l-4 border-l-[#7c3aed] px-5 py-4 sm:flex-row sm:items-center sm:justify-between">
            <div className="min-w-0 space-y-0.5">
              <div className="text-[10.5px] font-semibold uppercase tracking-wider text-violet-700">
                Latest Analyzed Repository
              </div>
              <div className="flex items-center gap-2">
                <FolderGit2 className="h-4 w-4 shrink-0 text-[#3730a3]" />
                <span className="truncate font-mono text-sm font-bold text-ink">
                  {repoDisplay}
                </span>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2.5 text-xs">
              <span className="inline-flex items-center gap-1.5 rounded-lg border border-indigo-200 bg-indigo-50 px-2.5 py-1 font-mono font-medium text-indigo-800">
                <GitCommitHorizontal className="h-3.5 w-3.5 text-indigo-600" />
                {current.metadata.base_ref.slice(0, 7)} →{" "}
                {current.metadata.target_ref.slice(0, 7)}
              </span>
              <button
                type="button"
                onClick={() => {
                  if (!activeResult && latestHistory) {
                    openHistoryEntry(latestHistory);
                  }
                  navigate("/risk");
                }}
                className="rounded-lg bg-violet-50 px-3 py-1 font-semibold text-violet-700 transition-colors hover:bg-violet-100"
              >
                Risk Report →
              </button>
              <button
                type="button"
                onClick={() => {
                  if (!activeResult && latestHistory) {
                    openHistoryEntry(latestHistory);
                  }
                  navigate("/explorer");
                }}
                className="rounded-lg bg-teal-50 px-3 py-1 font-semibold text-teal-700 transition-colors hover:bg-teal-100"
              >
                Open Graph →
              </button>
            </div>
          </section>

          <AnalysisCoverageBanner coverage={cov ?? undefined} compact />

          {/* Four Colored-Accent KPI Cards with Animated Counters */}
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
            {/* Risk Score */}
            <div className="surface-card card-interactive cl-stagger-1 rounded-2xl border-indigo-100 bg-gradient-to-br from-white via-white to-orange-50/45 p-5">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
                  Risk Category &amp; Score
                </span>
                <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-orange-100 text-orange-600">
                  <ShieldAlert className="h-4 w-4" />
                </span>
              </div>
              {ra ? (
                <div className="mt-3 flex items-baseline gap-2.5">
                  <span className="font-mono text-2xl font-bold tracking-tight text-ink">
                    {formatRiskScore(v2Score)}
                  </span>
                  <span
                    className={cn(
                      "rounded-md border px-2 py-0.5 text-[10.5px] font-bold",
                      v2Category
                        ? riskCategoryTone(v2Category)
                        : riskLevelTone(ra.level),
                    )}
                  >
                    {v2Category ?? ra.level}
                  </span>
                </div>
              ) : (
                <div className="mt-3 font-mono text-2xl font-bold text-ink-subtle">
                  N/A
                </div>
              )}
              <p className="mt-1.5 text-xs text-ink-muted">
                {cov?.analysis_status === "NoSupportedFiles"
                  ? "No supported source code analyzed · completeness 0%"
                  : "Review-priority heuristic"}
              </p>
            </div>

            {/* Separate Analysis Confidence */}
            <div className="surface-card card-interactive cl-stagger-2 rounded-2xl border-teal-100 bg-gradient-to-br from-white via-white to-teal-50/55 p-5">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
                  Analysis Confidence
                </span>
                <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-teal-100 text-teal-700">
                  <ShieldCheck className="h-4 w-4" />
                </span>
              </div>
              {conf ? (
                <div className="mt-3 flex items-baseline gap-2.5">
                  <AnimatedNumber
                    value={conf.score_pct}
                    suffix="%"
                    className="font-mono text-2xl font-bold tracking-tight text-ink"
                  />
                  <span
                    className={cn(
                      "rounded-md border px-2 py-0.5 text-[10.5px] font-bold",
                      confidenceBandTone(conf.band),
                    )}
                  >
                    {conf.band}
                  </span>
                </div>
              ) : (
                <div className="mt-3 font-mono text-2xl font-bold text-ink">
                  {ra ? `${ra.data_completeness_pct}%` : "N/A"}
                </div>
              )}
              <p className="mt-1.5 text-xs text-ink-muted">
                Independent of risk score
              </p>
            </div>

            {/* Changed Files & Functions */}
            <div className="surface-card card-interactive cl-stagger-3 rounded-2xl border-indigo-100 bg-gradient-to-br from-white via-white to-indigo-50/55 p-5">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
                  Changed Surface
                </span>
                <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-indigo-100 text-[#3730a3]">
                  <Activity className="h-4 w-4" />
                </span>
              </div>
              <div className="mt-3 flex items-baseline gap-2 font-mono text-2xl font-bold tracking-tight text-ink">
                <AnimatedNumber
                  value={
                    cov ? cov.total_changed_files : current.changed_files.length
                  }
                />
                <span className="text-xs font-medium text-ink-muted">
                  files · {current.metadata.total_changed_functions} fn
                </span>
              </div>
              <p className="mt-1.5 text-xs text-ink-muted">
                {cov?.analysis_status === "NoSupportedFiles"
                  ? `0 analyzed · ${cov.unsupported_file_count} unsupported (${formatUnsupportedExtensions(cov)})`
                  : cov
                    ? `${cov.analyzed_file_count} analyzed · ${cov.unsupported_file_count} unsupported`
                    : `${current.metadata.files_with_function_hits} file(s) with function hits`}
              </p>
            </div>

            {/* Impact & Resolution */}
            <div className="surface-card card-interactive cl-stagger-4 rounded-2xl border-violet-100 bg-gradient-to-br from-white via-white to-violet-50/55 p-5">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
                  Blast Radius
                </span>
                <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-violet-100 text-[#7c3aed]">
                  <GitGraph className="h-4 w-4" />
                </span>
              </div>
              <div className="mt-3 flex items-baseline gap-2 font-mono text-2xl font-bold tracking-tight text-ink">
                <span>
                  {formatNullableCount(
                    current.graph_stats
                      ? current.directly_impacted.length
                      : null,
                  )}
                </span>
                <span className="text-xs font-medium text-ink-muted">
                  direct ·{" "}
                  {formatNullableCount(
                    current.graph_stats
                      ? current.indirectly_impacted.length
                      : null,
                  )}{" "}
                  indirect
                </span>
              </div>
              <p className="mt-1.5 font-mono text-xs text-violet-700">
                {rm && rm.resolution_ratio_pct !== null
                  ? `${rm.resolution_ratio_pct}% resolved (${rm.resolved_call_sites}/${rm.total_call_sites})`
                  : "Resolution ratio N/A"}
              </p>
            </div>
          </div>

          {/* Visual progress health row */}
          <div className="grid gap-4 lg:grid-cols-3">
            <div className="surface-card space-y-2.5 rounded-2xl p-5">
              <div className="flex items-center justify-between text-xs">
                <span className="font-semibold text-ink">
                  Dependency Resolution
                </span>
                <span className="font-mono font-bold text-teal-700">
                  {rm?.resolution_ratio_pct !== null &&
                  rm?.resolution_ratio_pct !== undefined
                    ? `${rm.resolution_ratio_pct}%`
                    : "N/A"}
                </span>
              </div>
              <AnimatedBar
                value={rm?.resolution_ratio_pct ?? 0}
                tone="teal"
                label="Dependency resolution percentage"
              />
              <p className="text-[11px] text-ink-muted">
                {rm
                  ? `${rm.resolved_call_sites.toLocaleString()} resolved · ${rm.unresolved_call_sites.toLocaleString()} unresolved · ${rm.unsupported_call_sites.toLocaleString()} unsupported`
                  : "Graph analysis disabled for this run."}
              </p>
            </div>

            <div className="surface-card space-y-2.5 rounded-2xl p-5">
              <div className="flex items-center justify-between text-xs">
                <span className="font-semibold text-ink">
                  Analysis Confidence
                </span>
                <span className="font-mono font-bold text-indigo-700">
                  {conf ? `${conf.score_pct}%` : "N/A"}
                </span>
              </div>
              <AnimatedBar
                value={conf?.score_pct ?? 0}
                tone="indigo"
                delayMs={100}
                label="Analysis confidence percentage"
              />
              <p className="text-[11px] text-ink-muted">
                Reflects static evidence completeness, not bug probability.
              </p>
            </div>

            <div className="surface-card space-y-2.5 rounded-2xl p-5">
              <div className="flex items-center justify-between text-xs">
                <span className="font-semibold text-ink">
                  Language Coverage
                </span>
                <span className="font-mono font-bold text-emerald-700">
                  {conf ? `${conf.language_coverage_pct}%` : "N/A"}
                </span>
              </div>
              <AnimatedBar
                value={conf?.language_coverage_pct ?? 0}
                tone="emerald"
                delayMs={180}
                label="Language coverage percentage"
              />
              <p className="text-[11px] text-ink-muted">
                {cov
                  ? `${cov.analyzed_file_count} of ${cov.total_changed_files} changed files analyzed.`
                  : "Coverage report unavailable."}
              </p>
            </div>
          </div>

          {ra?.summary_explanation && (
            <section className="surface-card rounded-2xl border-indigo-100 bg-gradient-to-r from-indigo-50/60 via-white to-violet-50/50 p-5">
              <div className="mb-1.5 flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-[#3730a3]">
                <Gauge className="h-3.5 w-3.5 text-[#7c3aed]" />
                Risk Intelligence Summary
              </div>
              <p className="text-sm leading-relaxed text-ink-secondary">
                {ra.summary_explanation}
              </p>
            </section>
          )}
        </>
      ) : (
        <div className="grid gap-4 md:grid-cols-3">
          <div className="surface-card card-interactive cl-stagger-1 rounded-2xl bg-gradient-to-br from-white to-teal-50/60 p-5">
            <span className="mb-3 flex h-9 w-9 items-center justify-center rounded-xl bg-teal-100 text-teal-700">
              <FolderGit2 className="h-4.5 w-4.5" />
            </span>
            <h3 className="text-sm font-semibold text-ink">
              1. Load any GitHub repo
            </h3>
            <p className="mt-1 text-xs leading-relaxed text-ink-muted">
              Analyze public repositories instantly or connect GitHub OAuth for
              private repos. Latest commits are discovered automatically.
            </p>
          </div>
          <div className="surface-card card-interactive cl-stagger-2 rounded-2xl bg-gradient-to-br from-white to-violet-50/60 p-5">
            <span className="mb-3 flex h-9 w-9 items-center justify-center rounded-xl bg-violet-100 text-[#7c3aed]">
              <Layers className="h-4.5 w-4.5" />
            </span>
            <h3 className="text-sm font-semibold text-ink">
              2. Map real dependencies
            </h3>
            <p className="mt-1 text-xs leading-relaxed text-ink-muted">
              Tree-sitter parses Rust, JS/JSX, and TS/TSX from committed Git
              blobs with strict conservative call resolution.
            </p>
          </div>
          <div className="surface-card card-interactive cl-stagger-3 rounded-2xl bg-gradient-to-br from-white to-amber-50/60 p-5">
            <span className="mb-3 flex h-9 w-9 items-center justify-center rounded-xl bg-amber-100 text-amber-700">
              <ShieldAlert className="h-4.5 w-4.5" />
            </span>
            <h3 className="text-sm font-semibold text-ink">
              3. Review risk &amp; confidence
            </h3>
            <p className="mt-1 text-xs leading-relaxed text-ink-muted">
              Risk Intelligence v2 scores blast radius, complexity, test
              activity, and resolution quality separately from confidence.
            </p>
          </div>
        </div>
      )}

      {/* Recent Repositories + Activity */}
      <div className="grid gap-4 lg:grid-cols-2">
        <section className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold text-ink">
              <FolderGit2 className="h-4 w-4 text-[#7c3aed]" />
              Recent Repositories
            </div>
            <Link
              to="/workspace"
              className="text-xs font-semibold text-[#3730a3] hover:text-[#7c3aed]"
            >
              Analyze another →
            </Link>
          </div>
          {recentGitHub.length === 0 ? (
            <p className="text-xs text-ink-muted">
              GitHub repositories you analyze appear here for one-click reload.
            </p>
          ) : (
            <div className="flex flex-wrap gap-2">
              {recentGitHub.map((repo) => (
                <button
                  key={repo.path}
                  type="button"
                  onClick={() => {
                    updateForm({ repo_path: repo.path });
                    navigate("/workspace");
                  }}
                  className="rounded-lg border border-indigo-100 bg-indigo-50/50 px-3 py-1.5 font-mono text-xs font-medium text-[#3730a3] transition-all hover:-translate-y-0.5 hover:border-indigo-300 hover:bg-indigo-50"
                  title={`Last analyzed ${formatTimestamp(repo.lastUsedAt)}`}
                >
                  {repo.path.replace("https://github.com/", "")}
                </button>
              ))}
            </div>
          )}
        </section>

        <section className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold text-ink">
              <Clock className="h-4 w-4 text-teal-600" />
              Recent Activity
            </div>
            <Link
              to="/history"
              className="text-xs font-semibold text-teal-700 hover:text-teal-800"
            >
              View all →
            </Link>
          </div>
          {history.length === 0 ? (
            <p className="text-xs text-ink-muted">
              Completed analyses are recorded in your browser history.
            </p>
          ) : (
            <ul className="divide-y divide-border-subtle">
              {history.slice(0, 3).map((entry) => (
                <li
                  key={entry.id}
                  className="flex items-center justify-between gap-3 py-2 text-xs"
                >
                  <div className="min-w-0">
                    <div className="truncate font-mono font-semibold text-ink">
                      {entry.request.repo_path.replace(
                        /^https:\/\/github\.com\//i,
                        "",
                      )}
                    </div>
                    <div className="text-[11px] text-ink-muted">
                      {entry.request.base_ref.slice(0, 7)} →{" "}
                      {entry.request.target_ref.slice(0, 7)} ·{" "}
                      {formatTimestamp(entry.createdAt)}
                    </div>
                  </div>
                  {entry.summary.riskLevel && (
                    <span
                      className={cn(
                        "shrink-0 rounded border px-1.5 py-0.5 text-[10px] font-semibold",
                        riskLevelTone(entry.summary.riskLevel),
                      )}
                    >
                      {formatRiskScore(entry.summary.riskScore)}
                    </span>
                  )}
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    </div>
  );
}
