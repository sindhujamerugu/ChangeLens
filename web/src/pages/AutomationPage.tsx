import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  GitBranch,
  Loader2,
  PauseCircle,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  Square,
  Trash2,
  Webhook,
  XCircle,
} from "lucide-react";
import { useCallback, useEffect, useState, type FormEvent } from "react";
import { AnimatedNumber } from "@/components/shared/AnimatedNumber";
import { ErrorPanel } from "@/components/shared/ErrorPanel";
import {
  ApiError,
  cancelAutomationJob,
  connectMonitoredRepo,
  disconnectMonitoredRepo,
  getAutomationStatus,
  listAutomationJobs,
  listMonitoredRepos,
  retryAutomationJob,
  triggerManualAutomationAnalyze,
  updateMonitoredRepo,
} from "@/lib/api-client";
import { confidenceBandTone } from "@/lib/format";
import { cn } from "@/lib/utils";
import type {
  AnalysisJobDto,
  AutomationStatusDto,
  JobStatusDto,
  MonitoredRepoDto,
} from "@/types/api";

function riskCategoryTone(cat: string | null): string {
  switch (cat) {
    case "CRITICAL":
      return "border-red-200 bg-red-50 text-red-800";
    case "HIGH":
      return "border-orange-200 bg-orange-50 text-orange-800";
    case "MEDIUM":
      return "border-amber-200 bg-amber-50 text-amber-800";
    case "LOW":
      return "border-emerald-200 bg-emerald-50 text-emerald-800";
    default:
      return "border-slate-200 bg-slate-50 text-slate-700";
  }
}

function jobStatusTone(status: JobStatusDto): string {
  switch (status) {
    case "completed":
      return "border-emerald-200 bg-emerald-50 text-emerald-800";
    case "running":
      return "border-indigo-200 bg-indigo-50 text-indigo-800";
    case "pending":
      return "border-cyan-200 bg-cyan-50 text-cyan-800";
    case "failed":
      return "border-red-200 bg-red-50 text-red-800";
    case "cancelled":
    default:
      return "border-slate-200 bg-slate-100 text-slate-700";
  }
}

function formatUnixTime(secs: number | null): string {
  if (!secs) return "Never";
  return new Date(secs * 1000).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function AutomationPage() {
  const [status, setStatus] = useState<AutomationStatusDto | null>(null);
  const [repos, setRepos] = useState<MonitoredRepoDto[]>([]);
  const [jobs, setJobs] = useState<AnalysisJobDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ApiError | null>(null);

  const [repoUrl, setRepoUrl] = useState("");
  const [branchesInput, setBranchesInput] = useState("main");
  const [connecting, setConnecting] = useState(false);
  const [busyRepoKey, setBusyRepoKey] = useState<string | null>(null);

  const refreshAll = useCallback(async () => {
    try {
      const [s, r, j] = await Promise.all([
        getAutomationStatus(),
        listMonitoredRepos(),
        listAutomationJobs(),
      ]);
      setStatus(s);
      setRepos(r.repositories);
      setJobs(j.jobs);
      setError(null);
    } catch (err) {
      setError(
        err instanceof ApiError
          ? err
          : new ApiError({
              status: 0,
              code: "AUTOMATION_LOAD_ERROR",
              message:
                err instanceof Error
                  ? err.message
                  : "Failed to load automation status.",
            }),
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshAll();
    const id = window.setInterval(() => {
      void refreshAll();
    }, 5000);
    return () => window.clearInterval(id);
  }, [refreshAll]);

  const handleConnect = async (e: FormEvent) => {
    e.preventDefault();
    if (!repoUrl.trim()) return;
    setConnecting(true);
    setError(null);
    try {
      const branches = branchesInput
        .split(",")
        .map((b) => b.trim())
        .filter(Boolean);
      await connectMonitoredRepo({
        repo_url: repoUrl.trim(),
        enabled: true,
        monitored_branches: branches,
      });
      setRepoUrl("");
      await refreshAll();
    } catch (err) {
      setError(
        err instanceof ApiError
          ? err
          : new ApiError({
              status: 0,
              code: "CONNECT_REPO_ERROR",
              message: "Could not connect repository.",
            }),
      );
    } finally {
      setConnecting(false);
    }
  };

  const handleToggleEnabled = async (repo: MonitoredRepoDto) => {
    setBusyRepoKey(repo.repo_key);
    try {
      await updateMonitoredRepo(repo.owner, repo.repo, {
        enabled: !repo.enabled,
      });
      await refreshAll();
    } catch (err) {
      if (err instanceof ApiError) setError(err);
    } finally {
      setBusyRepoKey(null);
    }
  };

  const handleDisconnect = async (repo: MonitoredRepoDto) => {
    setBusyRepoKey(repo.repo_key);
    try {
      await disconnectMonitoredRepo(repo.owner, repo.repo);
      await refreshAll();
    } catch (err) {
      if (err instanceof ApiError) setError(err);
    } finally {
      setBusyRepoKey(null);
    }
  };

  const handleManualAnalyze = async (repo: MonitoredRepoDto) => {
    setBusyRepoKey(repo.repo_key);
    setError(null);
    try {
      await triggerManualAutomationAnalyze(repo.owner, repo.repo);
      await refreshAll();
    } catch (err) {
      if (err instanceof ApiError) setError(err);
    } finally {
      setBusyRepoKey(null);
    }
  };

  const activeJobs =
    (status?.pending_jobs ?? 0) + (status?.running_jobs ?? 0);

  return (
    <div className="space-y-6">
      {/* Hero header */}
      <section className="hero-brand-card relative overflow-hidden rounded-2xl p-6 text-white sm:p-7">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -right-16 -top-16 h-60 w-60 rounded-full bg-cyan-400/25 blur-3xl"
        />
        <div className="relative z-10 flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
          <div className="space-y-1.5">
            <span className="inline-flex items-center gap-1.5 rounded-full border border-white/20 bg-white/12 px-3 py-0.5 text-[11px] font-semibold uppercase tracking-wider text-cyan-100">
              <Webhook className="h-3 w-3" />
              GitHub Webhook Automation
            </span>
            <h2 className="text-2xl font-bold tracking-tight">
              Automated Change-Impact Pipeline
            </h2>
            <p className="max-w-2xl text-sm text-indigo-100/90">
              Connect GitHub repositories to trigger background Risk Intelligence
              v2.1 analyses automatically on push and pull request events.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2.5">
            <span
              className={cn(
                "inline-flex items-center gap-1.5 rounded-xl border px-3 py-1.5 text-xs font-semibold backdrop-blur-sm",
                status?.webhook_configured
                  ? "border-emerald-300/40 bg-emerald-500/20 text-emerald-50"
                  : "border-amber-300/40 bg-amber-500/20 text-amber-50",
              )}
            >
              {status?.webhook_configured ? (
                <CheckCircle2 className="h-3.5 w-3.5" />
              ) : (
                <AlertTriangle className="h-3.5 w-3.5" />
              )}
              {status?.webhook_configured
                ? "Webhook Secret Active"
                : "Webhook Secret Not Set"}
            </span>
            <button
              type="button"
              onClick={() => void refreshAll()}
              className="inline-flex items-center gap-1.5 rounded-xl bg-white px-3.5 py-2 text-xs font-semibold text-indigo-900 shadow-sm transition-transform hover:-translate-y-0.5"
            >
              <RefreshCw className="h-3.5 w-3.5" />
              Refresh
            </button>
          </div>
        </div>
      </section>

      {error && (
        <ErrorPanel error={error} onDismiss={() => setError(null)} />
      )}

      {/* KPI Strip */}
      <section className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div className="surface-card card-interactive rounded-2xl border-l-4 border-l-indigo-500 p-4">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-indigo-800/80">
            Monitored Repos
          </div>
          <div className="mt-1.5 font-mono text-2xl font-bold text-ink">
            <AnimatedNumber value={status?.monitored_repo_count ?? 0} />
          </div>
          <p className="mt-0.5 text-xs text-ink-subtle">
            {status?.enabled_repo_count ?? 0} active
          </p>
        </div>
        <div className="surface-card card-interactive rounded-2xl border-l-4 border-l-teal-500 p-4">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-teal-800/80">
            Active Queue
          </div>
          <div className="mt-1.5 flex items-center gap-2 font-mono text-2xl font-bold text-teal-700">
            <AnimatedNumber value={activeJobs} />
            {activeJobs > 0 && (
              <Loader2 className="h-4 w-4 animate-spin text-teal-600" />
            )}
          </div>
          <p className="mt-0.5 text-xs text-ink-subtle">
            {status?.pending_jobs ?? 0} pending · {status?.running_jobs ?? 0}{" "}
            running
          </p>
        </div>
        <div className="surface-card card-interactive rounded-2xl border-l-4 border-l-emerald-500 p-4">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-emerald-800/80">
            Completed Jobs
          </div>
          <div className="mt-1.5 font-mono text-2xl font-bold text-emerald-700">
            <AnimatedNumber value={status?.completed_jobs ?? 0} />
          </div>
          <p className="mt-0.5 text-xs text-ink-subtle">
            {status?.tracked_deliveries ?? 0} delivery ID(s) tracked
          </p>
        </div>
        <div className="surface-card card-interactive rounded-2xl border-l-4 border-l-red-400 p-4">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-red-800/80">
            Failed Jobs
          </div>
          <div className="mt-1.5 font-mono text-2xl font-bold text-red-700">
            <AnimatedNumber value={status?.failed_jobs ?? 0} />
          </div>
          <p className="mt-0.5 text-xs text-ink-subtle">
            {status?.cancelled_jobs ?? 0} cancelled
          </p>
        </div>
      </section>

      {/* Connect repository form */}
      <section className="surface-card rounded-2xl p-5 sm:p-6">
        <div className="flex flex-wrap items-center justify-between gap-2 pb-4">
          <div>
            <h3 className="text-sm font-bold text-ink">
              Connect GitHub Repository
            </h3>
            <p className="mt-0.5 text-xs text-ink-muted">
              Configure webhook destination{" "}
              <code className="rounded bg-indigo-50 px-1.5 py-0.5 font-mono text-[11px] text-indigo-900">
                POST /api/github/webhook
              </code>{" "}
              with <code className="font-mono text-[11px]">push</code> and{" "}
              <code className="font-mono text-[11px]">pull_request</code>{" "}
              events signed by <code className="font-mono text-[11px]">GITHUB_WEBHOOK_SECRET</code>.
            </p>
          </div>
        </div>

        <form
          onSubmit={handleConnect}
          className="grid gap-3 md:grid-cols-[1fr_220px_auto]"
        >
          <input
            type="url"
            value={repoUrl}
            onChange={(e) => setRepoUrl(e.target.value)}
            placeholder="https://github.com/owner/repository"
            required
            className="rounded-xl border border-border-strong bg-white px-3.5 py-2.5 font-mono text-sm text-ink placeholder:text-ink-subtle focus:border-violet-600 focus:outline-none focus:ring-4 focus:ring-violet-500/12"
          />
          <input
            type="text"
            value={branchesInput}
            onChange={(e) => setBranchesInput(e.target.value)}
            placeholder="main, develop (blank = all)"
            aria-label="Monitored branches"
            className="rounded-xl border border-border-strong bg-white px-3.5 py-2.5 font-mono text-xs text-ink placeholder:text-ink-subtle focus:border-violet-600 focus:outline-none focus:ring-4 focus:ring-violet-500/12"
          />
          <button
            type="submit"
            disabled={connecting}
            className="cta-gradient inline-flex items-center justify-center gap-1.5 rounded-xl px-5 py-2.5 text-sm font-semibold disabled:opacity-55"
          >
            <Plus className="h-4 w-4" />
            {connecting ? "Connecting…" : "Connect"}
          </button>
        </form>
      </section>

      {/* Monitored repositories */}
      <section className="space-y-3">
        <h3 className="text-sm font-bold text-ink">
          Monitored Repositories ({repos.length})
        </h3>
        {loading ? (
          <div className="surface-card cl-shimmer h-20 rounded-2xl" />
        ) : repos.length === 0 ? (
          <div className="surface-card rounded-2xl p-6 text-sm text-ink-muted">
            No repositories connected for automation yet. Add one above to enable
            webhook tracking and manual background runs.
          </div>
        ) : (
          <div className="grid gap-3 md:grid-cols-2">
            {repos.map((repo) => (
              <div
                key={repo.repo_key}
                className="surface-card card-interactive flex flex-col justify-between gap-4 rounded-2xl border-l-4 border-l-violet-500 p-5"
              >
                <div className="space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-mono text-sm font-bold text-ink">
                      {repo.full_name}
                    </span>
                    <span
                      className={cn(
                        "rounded-md border px-2 py-0.5 text-[10.5px] font-semibold",
                        repo.enabled
                          ? "border-emerald-200 bg-emerald-50 text-emerald-800"
                          : "border-slate-200 bg-slate-100 text-slate-600",
                      )}
                    >
                      {repo.enabled ? "Auto Enabled" : "Paused"}
                    </span>
                  </div>

                  <div className="flex flex-wrap items-center gap-2 text-[11px] text-ink-muted">
                    <span className="inline-flex items-center gap-1 rounded bg-canvas px-2 py-0.5 font-mono">
                      <GitBranch className="h-3 w-3 text-indigo-600" />
                      {repo.monitored_branches.length > 0
                        ? repo.monitored_branches.join(", ")
                        : "all branches"}
                    </span>
                    {repo.last_analyzed_sha && (
                      <span className="rounded bg-teal-50 px-2 py-0.5 font-mono text-teal-800">
                        {repo.last_analyzed_sha.slice(0, 7)}
                      </span>
                    )}
                    <span>Last event: {formatUnixTime(repo.last_event_at_secs)}</span>
                  </div>

                  <div className="flex flex-wrap items-center gap-2 pt-1">
                    {repo.last_risk_category && (
                      <span
                        className={cn(
                          "inline-flex items-center gap-1 rounded-md border px-2 py-0.5 font-mono text-[11px] font-semibold",
                          riskCategoryTone(repo.last_risk_category),
                        )}
                      >
                        <ShieldAlert className="h-3 w-3" />
                        {repo.last_risk_score !== null
                          ? `${repo.last_risk_score}/100 `
                          : ""}
                        {repo.last_risk_category}
                      </span>
                    )}
                    {repo.last_confidence_band && (
                      <span
                        className={cn(
                          "rounded-md border px-2 py-0.5 font-mono text-[11px] font-medium",
                          confidenceBandTone(
                            repo.last_confidence_band as
                              | "NONE"
                              | "LOW"
                              | "MEDIUM"
                              | "HIGH",
                          ),
                        )}
                      >
                        Conf: {repo.last_confidence_pct ?? 0}%{" "}
                        {repo.last_confidence_band}
                      </span>
                    )}
                  </div>

                  {repo.last_error && (
                    <div className="flex items-start gap-1.5 rounded-lg border border-red-200 bg-red-50 px-2.5 py-1.5 text-[11px] text-red-800">
                      <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                      <span className="truncate">{repo.last_error}</span>
                    </div>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-2 border-t border-border-subtle pt-3">
                  <button
                    type="button"
                    disabled={busyRepoKey === repo.repo_key}
                    onClick={() => void handleManualAnalyze(repo)}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-indigo-200 bg-indigo-50 px-2.5 py-1.5 text-xs font-semibold text-indigo-800 transition-colors hover:bg-indigo-100 disabled:opacity-50"
                  >
                    <Play className="h-3 w-3 fill-current" />
                    Analyze Latest
                  </button>
                  <button
                    type="button"
                    disabled={busyRepoKey === repo.repo_key}
                    onClick={() => void handleToggleEnabled(repo)}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-border-subtle bg-white px-2.5 py-1.5 text-xs font-medium text-ink-secondary hover:bg-surface-elevated disabled:opacity-50"
                  >
                    <PauseCircle className="h-3.5 w-3.5" />
                    {repo.enabled ? "Pause" : "Enable"}
                  </button>
                  <button
                    type="button"
                    disabled={busyRepoKey === repo.repo_key}
                    onClick={() => void handleDisconnect(repo)}
                    className="ml-auto rounded-lg border border-border-subtle p-1.5 text-ink-subtle hover:border-red-200 hover:bg-red-50 hover:text-red-700 disabled:opacity-50"
                    aria-label={`Disconnect ${repo.full_name}`}
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Background job queue */}
      <section className="space-y-3">
        <h3 className="text-sm font-bold text-ink">
          Recent Background Analyses ({jobs.length})
        </h3>
        {jobs.length === 0 ? (
          <div className="surface-card flex items-center gap-2.5 rounded-2xl p-5 text-sm text-ink-muted">
            <Clock className="h-4 w-4 text-ink-subtle" />
            <span>
              No automated or manual background jobs queued yet.
            </span>
          </div>
        ) : (
          <div className="space-y-2.5">
            {jobs.map((job) => (
              <div
                key={job.id}
                className="surface-card flex flex-col gap-3 rounded-2xl p-4 lg:flex-row lg:items-center lg:justify-between"
              >
                <div className="min-w-0 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-mono text-xs font-bold text-ink">
                      {job.owner}/{job.repo}
                    </span>
                    <span className="rounded bg-teal-50 px-2 py-0.5 font-mono text-[10.5px] font-medium text-teal-800">
                      {job.branch} · {job.event_type}
                      {job.pr_number ? ` #${job.pr_number}` : ""}
                    </span>
                    <span
                      className={cn(
                        "rounded-md border px-2 py-0.5 font-mono text-[10.5px] font-semibold uppercase",
                        jobStatusTone(job.status),
                      )}
                    >
                      {job.status}
                    </span>
                    <span className="font-mono text-[10.5px] text-ink-subtle">
                      {job.base_sha.slice(0, 7)} → {job.target_sha.slice(0, 7)}
                    </span>
                  </div>
                  {job.result_summary && (
                    <p className="text-xs text-ink-muted">
                      Risk:{" "}
                      <strong className="text-ink">
                        {job.result_summary.risk_v2_score ?? "N/A"}/100{" "}
                        {job.result_summary.risk_v2_category}
                      </strong>{" "}
                      · Conf:{" "}
                      <strong className="text-ink">
                        {job.result_summary.confidence_pct ?? 0}%{" "}
                        {job.result_summary.confidence_band}
                      </strong>{" "}
                      · {job.result_summary.direct_impacted} direct /{" "}
                      {job.result_summary.indirect_impacted} indirect
                    </p>
                  )}
                  {job.error && (
                    <p className="text-xs text-red-700">{job.error}</p>
                  )}
                </div>

                <div className="flex shrink-0 items-center gap-2 text-xs">
                  <span className="font-mono text-[10.5px] text-ink-subtle">
                    {formatUnixTime(job.created_at_secs)} · try {job.attempts}/
                    {job.max_attempts}
                  </span>
                  {(job.status === "pending" || job.status === "running") && (
                    <button
                      type="button"
                      onClick={() =>
                        void cancelAutomationJob(job.id).then(refreshAll)
                      }
                      className="inline-flex items-center gap-1 rounded-lg border border-red-200 bg-red-50 px-2.5 py-1 font-medium text-red-700 hover:bg-red-100"
                    >
                      <Square className="h-3 w-3 fill-current" />
                      Cancel
                    </button>
                  )}
                  {(job.status === "failed" || job.status === "cancelled") && (
                    <button
                      type="button"
                      onClick={() =>
                        void retryAutomationJob(job.id).then(refreshAll)
                      }
                      className="inline-flex items-center gap-1 rounded-lg border border-indigo-200 bg-indigo-50 px-2.5 py-1 font-medium text-indigo-800 hover:bg-indigo-100"
                    >
                      <RotateCcw className="h-3 w-3" />
                      Retry
                    </button>
                  )}
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
