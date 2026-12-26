import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ExternalLink,
  GitBranch,
  GitCommitHorizontal,
  GitGraph,
  GitMerge,
  Globe,
  Info,
  Lock,
  LogOut,
  Play,
  RefreshCw,
  Search,
  ShieldAlert,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { AnalyzingOverlay } from "@/components/shared/AnalyzingOverlay";
import { ErrorPanel } from "@/components/shared/ErrorPanel";
import { useWorkspace } from "@/context/WorkspaceContext";
import {
  ApiError,
  analyzeGitHubRepo,
  discoverGitHubRepo,
  getGitHubStatus,
  listGitHubRepos,
  logoutGitHub,
} from "@/lib/api-client";
import { cn } from "@/lib/utils";
import type {
  GitHubCommitDto,
  GitHubRepoDiscoveryResponse,
  GitHubRepoSummaryDto,
  GitHubStatusResponse,
} from "@/types/api";

function formatIsoTime(iso: string): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function CommitCard({
  role,
  commit,
  accent,
}: {
  role: string;
  commit: GitHubCommitDto;
  accent: "cyan" | "violet";
}) {
  return (
    <div
      className={cn(
        "rounded-xl border p-3.5",
        accent === "cyan"
          ? "border-cyan-accent/35 bg-cyan-accent/8"
          : "border-violet-accent/35 bg-violet-accent/8",
      )}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span
          className={cn(
            "text-[10px] font-semibold uppercase tracking-wider",
            accent === "cyan" ? "text-cyan-300" : "text-violet-300",
          )}
        >
          {role}
        </span>
        <span className="rounded bg-canvas/80 px-1.5 py-0.5 font-mono text-[10.5px] font-semibold text-ink">
          {commit.short_hash}
        </span>
      </div>
      <p
        className="mt-1.5 truncate text-xs font-semibold text-ink"
        title={commit.summary}
      >
        {commit.summary}
      </p>
      <p className="mt-1 text-[10.5px] text-ink-muted">
        {commit.author}
        {commit.timestamp ? ` · ${formatIsoTime(commit.timestamp)}` : ""}
      </p>
    </div>
  );
}

export function WorkspacePage() {
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const { recordSuccess, clearActiveResult, recentRepos } = useWorkspace();

  const [ghStatus, setGhStatus] = useState<GitHubStatusResponse | null>(null);
  const [statusLoading, setStatusLoading] = useState(true);
  const [oauthBannerError, setOauthBannerError] = useState<string | null>(null);

  const [repos, setRepos] = useState<GitHubRepoSummaryDto[]>([]);
  const [repoQuery, setRepoQuery] = useState("");
  const [repoPage, setRepoPage] = useState(1);
  const [repoHasNext, setRepoHasNext] = useState(false);
  const [reposLoading, setReposLoading] = useState(false);

  const [repoUrl, setRepoUrl] = useState("");
  const [discovery, setDiscovery] =
    useState<GitHubRepoDiscoveryResponse | null>(null);
  const [discovering, setDiscovering] = useState(false);
  const [discoverError, setDiscoverError] = useState<ApiError | null>(null);

  const [selectedParentSha, setSelectedParentSha] = useState<string>("");
  const [includeGraph, setIncludeGraph] = useState(true);
  const [includeRisk, setIncludeRisk] = useState(true);

  const [analyzing, setAnalyzing] = useState(false);
  const [analyzeError, setAnalyzeError] = useState<ApiError | null>(null);
  const analyzeAbortRef = useRef<AbortController | null>(null);

  const loadStatus = useCallback(async () => {
    setStatusLoading(true);
    try {
      const s = await getGitHubStatus();
      setGhStatus(s);
    } catch {
      setGhStatus({
        oauth_configured: false,
        oauth_config_error: "Unable to reach backend /api/github/status.",
        connected: false,
        user: null,
      });
    } finally {
      setStatusLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadStatus();
  }, [loadStatus]);

  useEffect(() => {
    const err = searchParams.get("github_error");
    if (err) {
      setOauthBannerError(`GitHub sign-in did not complete (${err}).`);
      searchParams.delete("github_error");
      setSearchParams(searchParams, { replace: true });
    } else if (searchParams.get("github") === "connected") {
      searchParams.delete("github");
      setSearchParams(searchParams, { replace: true });
    }
  }, [searchParams, setSearchParams]);

  const fetchUserRepos = useCallback(
    async (q: string, page: number) => {
      if (!ghStatus?.connected) return;
      setReposLoading(true);
      try {
        const res = await listGitHubRepos({ q, page, per_page: 20 });
        setRepos(res.repositories);
        setRepoHasNext(res.has_next);
      } catch (err) {
        if (err instanceof ApiError) setDiscoverError(err);
      } finally {
        setReposLoading(false);
      }
    },
    [ghStatus?.connected],
  );

  useEffect(() => {
    if (ghStatus?.connected) {
      void fetchUserRepos(repoQuery, repoPage);
    } else {
      setRepos([]);
    }
  }, [fetchUserRepos, ghStatus?.connected, repoPage, repoQuery]);

  const handleLogout = async () => {
    await logoutGitHub().catch(() => {});
    setDiscovery(null);
    setRepos([]);
    setSelectedParentSha("");
    clearActiveResult();
    await loadStatus();
  };

  const handleDiscover = async (payload: {
    repo_url?: string;
    owner?: string;
    repo?: string;
    branch?: string;
  }) => {
    setDiscoverError(null);
    setAnalyzeError(null);
    setSelectedParentSha("");
    setDiscovering(true);
    try {
      const res = await discoverGitHubRepo(payload);
      setDiscovery(res);
      setRepoUrl(res.repository.html_url);
      if (res.auto_comparison) {
        setSelectedParentSha(res.auto_comparison.base_commit.hash);
      } else {
        setSelectedParentSha("");
      }
    } catch (err) {
      setDiscovery(null);
      setDiscoverError(
        err instanceof ApiError
          ? err
          : new ApiError({
              status: 0,
              code: "UNKNOWN_ERROR",
              message:
                err instanceof Error
                  ? err.message
                  : "Failed to inspect GitHub repository.",
            }),
      );
    } finally {
      setDiscovering(false);
    }
  };

  const handleUrlSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!repoUrl.trim()) {
      setDiscoverError(
        new ApiError({
          status: 400,
          code: "INVALID_GITHUB_REQUEST",
          message: "Enter a public GitHub repository URL (https://github.com/owner/repo).",
        }),
      );
      return;
    }
    void handleDiscover({ repo_url: repoUrl.trim() });
  };

  const handleAnalyze = async () => {
    if (!discovery || !discovery.latest_commit) return;
    const baseSha = discovery.is_merge_commit
      ? selectedParentSha
      : discovery.auto_comparison?.base_commit.hash ?? "";
    if (!baseSha) return;

    analyzeAbortRef.current?.abort();
    const controller = new AbortController();
    analyzeAbortRef.current = controller;

    setAnalyzing(true);
    setAnalyzeError(null);
    try {
      const result = await analyzeGitHubRepo(
        {
          owner: discovery.repository.owner,
          repo: discovery.repository.name,
          branch: discovery.selected_branch,
          base_sha: baseSha,
          target_sha: discovery.latest_commit.hash,
          include_graph: includeGraph,
          include_risk: includeGraph ? includeRisk : false,
        },
        controller.signal,
      );
      if (analyzeAbortRef.current !== controller) return;
      recordSuccess(
        {
          repo_path: discovery.repository.html_url,
          base_ref: baseSha,
          target_ref: discovery.latest_commit.hash,
          include_graph: includeGraph,
          include_risk: includeGraph ? includeRisk : false,
        },
        result,
      );
      navigate("/results");
    } catch (err) {
      if (analyzeAbortRef.current === controller) {
        setAnalyzeError(
          err instanceof ApiError
            ? err
            : new ApiError({
                status: 0,
                code: "UNKNOWN_ERROR",
                message:
                  err instanceof Error ? err.message : "GitHub analysis failed.",
              }),
        );
      }
    } finally {
      if (analyzeAbortRef.current === controller) {
        analyzeAbortRef.current = null;
        setAnalyzing(false);
      }
    }
  };

  const canAnalyze = Boolean(
    discovery &&
      !discovery.is_empty &&
      discovery.latest_commit &&
      (discovery.is_merge_commit
        ? selectedParentSha.length === 40
        : discovery.auto_comparison !== null),
  );

  const recentGitHubUrls = recentRepos.filter((r) =>
    r.path.startsWith("https://github.com/"),
  );

  return (
    <div className="space-y-6">
      {/* 1. GitHub Connection Card */}
      <section className="surface-card rounded-2xl p-5 sm:p-6">
        <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
          <div className="space-y-1">
            <h2 className="text-lg font-semibold text-ink sm:text-xl">
              GitHub Repository Analysis
            </h2>
            <p className="text-sm text-ink-muted">
              Select a GitHub repository — ChangeLens automatically detects the
              selected branch’s latest commit and immediate parent without manual
              refs or local paths.
            </p>
          </div>

          <div className="shrink-0">
            {statusLoading ? (
              <span className="rounded-xl border border-border-subtle bg-canvas/70 px-3.5 py-2 text-xs text-ink-muted">
                Checking GitHub…
              </span>
            ) : ghStatus?.connected && ghStatus.user ? (
              <div className="flex items-center gap-2.5 rounded-xl border border-emerald-accent/35 bg-emerald-accent/10 px-3 py-1.5">
                {ghStatus.user.avatar_url && (
                  <img
                    src={ghStatus.user.avatar_url}
                    alt={ghStatus.user.login}
                    className="h-6 w-6 rounded-full"
                  />
                )}
                <span className="font-mono text-xs font-medium text-emerald-200">
                  @{ghStatus.user.login}
                </span>
                <button
                  type="button"
                  onClick={() => void handleLogout()}
                  className="inline-flex items-center gap-1 rounded-lg border border-border-subtle bg-canvas/70 px-2 py-1 text-[11px] text-ink-secondary hover:text-ink"
                >
                  <LogOut className="h-3 w-3" />
                  Disconnect
                </button>
              </div>
            ) : ghStatus?.oauth_configured ? (
              <a
                href="/api/github/auth/start"
                className="cta-gradient inline-flex items-center gap-2 rounded-xl px-4 py-2.5 text-sm font-semibold text-white"
              >
                <Globe className="h-4 w-4" />
                Connect GitHub
              </a>
            ) : (
              <span className="inline-flex items-center gap-1.5 rounded-xl border border-amber-accent/35 bg-amber-accent/10 px-3 py-2 text-xs text-amber-200">
                <Lock className="h-3.5 w-3.5" />
                OAuth not configured (public URLs active)
              </span>
            )}
          </div>
        </div>

        {oauthBannerError && (
          <div className="mt-4 flex items-center gap-2 rounded-xl border border-rose-accent/40 bg-rose-accent/10 px-3.5 py-2.5 text-xs text-rose-100">
            <AlertTriangle className="h-4 w-4 shrink-0 text-rose-accent" />
            <span>{oauthBannerError}</span>
          </div>
        )}

        {ghStatus && !ghStatus.oauth_configured && (
          <div className="mt-4 flex items-start gap-2 rounded-xl border border-border-subtle bg-canvas/55 px-3.5 py-2.5 text-[11px] text-ink-muted">
            <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-cyan-accent" />
            <span>
              {ghStatus.oauth_config_error ? (
                ghStatus.oauth_config_error
              ) : (
                <>
                  To connect private repositories via GitHub OAuth, set{" "}
                  <code className="font-mono text-ink-secondary">
                    GITHUB_CLIENT_ID
                  </code>
                  ,{" "}
                  <code className="font-mono text-ink-secondary">
                    GITHUB_CLIENT_SECRET
                  </code>
                  , and{" "}
                  <code className="font-mono text-ink-secondary">
                    GITHUB_OAUTH_REDIRECT_URI
                  </code>{" "}
                  (ending in{" "}
                  <code className="font-mono text-ink-secondary">
                    /api/github/callback
                  </code>
                  ) on the backend server. Public GitHub URLs work immediately
                  below.
                </>
              )}
            </span>
          </div>
        )}
      </section>

      {/* 2. Connected Repository Picker (when signed in) */}
      {ghStatus?.connected && (
        <section className="surface-card space-y-3 rounded-2xl p-5 sm:p-6">
          <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
            <h3 className="text-sm font-semibold text-ink">
              Your GitHub Repositories
            </h3>
            <div className="relative w-full sm:w-64">
              <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
              <input
                type="search"
                value={repoQuery}
                onChange={(e) => {
                  setRepoQuery(e.target.value);
                  setRepoPage(1);
                }}
                placeholder="Search repositories…"
                className="w-full rounded-xl border border-border-subtle bg-canvas/85 py-1.5 pl-9 pr-3 text-xs text-ink placeholder:text-ink-subtle focus:border-cyan-accent/55 focus:outline-none"
              />
            </div>
          </div>

          {reposLoading ? (
            <p className="py-4 text-center text-xs text-ink-muted">
              Loading repositories from GitHub…
            </p>
          ) : repos.length === 0 ? (
            <p className="py-4 text-center text-xs text-ink-muted">
              No repositories match your search.
            </p>
          ) : (
            <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
              {repos.map((r) => (
                <button
                  key={r.full_name}
                  type="button"
                  onClick={() =>
                    void handleDiscover({
                      owner: r.owner,
                      repo: r.name,
                      branch: r.default_branch,
                    })
                  }
                  className={cn(
                    "rounded-xl border p-3 text-left transition-colors hover:border-cyan-accent/50",
                    discovery?.repository.full_name === r.full_name
                      ? "border-cyan-accent/60 bg-cyan-accent/10"
                      : "border-border-subtle bg-canvas/60",
                  )}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate font-mono text-xs font-semibold text-ink">
                      {r.full_name}
                    </span>
                    {r.private ? (
                      <Lock className="h-3 w-3 shrink-0 text-amber-accent" />
                    ) : (
                      <Globe className="h-3 w-3 shrink-0 text-ink-subtle" />
                    )}
                  </div>
                  <div className="mt-1 flex items-center gap-2 text-[10px] text-ink-muted">
                    <span>{r.default_branch}</span>
                    {r.language && (
                      <>
                        <span>·</span>
                        <span>{r.language}</span>
                      </>
                    )}
                  </div>
                </button>
              ))}
            </div>
          )}

          {(repoPage > 1 || repoHasNext) && (
            <div className="flex items-center justify-end gap-2 pt-1 text-xs">
              <button
                type="button"
                disabled={repoPage <= 1 || reposLoading}
                onClick={() => setRepoPage((p) => Math.max(1, p - 1))}
                className="rounded-lg border border-border-subtle px-2.5 py-1 text-ink-secondary disabled:opacity-40"
              >
                Previous
              </button>
              <span className="font-mono text-ink-muted">Page {repoPage}</span>
              <button
                type="button"
                disabled={!repoHasNext || reposLoading}
                onClick={() => setRepoPage((p) => p + 1)}
                className="rounded-lg border border-border-subtle px-2.5 py-1 text-ink-secondary disabled:opacity-40"
              >
                Next
              </button>
            </div>
          )}
        </section>
      )}

      {/* 3. Public GitHub Repository URL */}
      <section className="surface-card space-y-3 rounded-2xl p-5 sm:p-6">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <label
            htmlFor="github-repo-url"
            className="text-xs font-semibold uppercase tracking-wider text-ink-secondary"
          >
            Public GitHub Repository URL
          </label>
          <button
            type="button"
            disabled={discovering || analyzing}
            onClick={() =>
              void handleDiscover({
                repo_url: "https://github.com/sindhujamerugu/ChangeLens",
              })
            }
            className="rounded-lg border border-cyan-accent/30 bg-cyan-accent/10 px-2.5 py-1 text-[11px] font-medium text-cyan-200 hover:bg-cyan-accent/20"
          >
            Load sindhujamerugu/ChangeLens
          </button>
        </div>

        <form onSubmit={handleUrlSubmit} className="flex flex-col gap-2 sm:flex-row">
          <input
            id="github-repo-url"
            type="url"
            value={repoUrl}
            disabled={discovering || analyzing}
            onChange={(e) => {
              setRepoUrl(e.target.value);
              setDiscoverError(null);
            }}
            placeholder="https://github.com/owner/repository"
            className="flex-1 rounded-xl border border-border-strong bg-canvas/85 px-4 py-3 font-mono text-sm text-ink placeholder:text-ink-subtle focus:border-cyan-accent/60 focus:outline-none focus:ring-2 focus:ring-cyan-accent/25"
            autoComplete="off"
            spellCheck={false}
          />
          <button
            type="submit"
            disabled={discovering || analyzing}
            className="inline-flex shrink-0 items-center justify-center gap-2 rounded-xl border border-cyan-accent/45 bg-cyan-accent/15 px-5 py-3 text-sm font-semibold text-cyan-100 transition-colors hover:bg-cyan-accent/25 disabled:opacity-55"
          >
            <Search className="h-4 w-4" />
            {discovering ? "Fetching…" : "Load Repository"}
          </button>
        </form>

        {recentGitHubUrls.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5 pt-1 text-[11px]">
            <span className="text-ink-subtle">Recent:</span>
            {recentGitHubUrls.slice(0, 5).map((r) => (
              <button
                key={r.path}
                type="button"
                disabled={discovering || analyzing}
                onClick={() => void handleDiscover({ repo_url: r.path })}
                className="rounded-lg border border-border-subtle bg-canvas/70 px-2 py-0.5 font-mono text-ink-secondary hover:border-cyan-accent/45"
              >
                {r.path.replace("https://github.com/", "")}
              </button>
            ))}
          </div>
        )}

        {discoverError && (
          <ErrorPanel
            error={discoverError}
            onDismiss={() => setDiscoverError(null)}
            onRetry={() =>
              repoUrl.trim()
                ? void handleDiscover({ repo_url: repoUrl.trim() })
                : undefined
            }
          />
        )}
      </section>

      {/* 4. Discovered Repository & Automatic Latest Two Commits */}
      {discovery && (
        <section
          aria-label="Selected GitHub repository"
          className="surface-card space-y-5 rounded-2xl p-5 sm:p-6"
        >
          <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
            <div className="space-y-1">
              <div className="flex flex-wrap items-center gap-2">
                <h3 className="font-mono text-base font-bold text-ink">
                  {discovery.repository.full_name}
                </h3>
                <span className="inline-flex items-center gap-1 rounded-md border border-border-subtle bg-canvas/80 px-2 py-0.5 text-[10px] text-ink-muted">
                  {discovery.repository.private ? (
                    <>
                      <Lock className="h-3 w-3 text-amber-accent" />
                      Private
                    </>
                  ) : (
                    <>
                      <Globe className="h-3 w-3" />
                      Public
                    </>
                  )}
                </span>
                {discovery.repository.language && (
                  <span className="rounded-md border border-cyan-accent/30 bg-cyan-accent/10 px-2 py-0.5 text-[10px] text-cyan-200">
                    {discovery.repository.language}
                  </span>
                )}
                <a
                  href={discovery.repository.html_url}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1 text-[11px] text-cyan-300 hover:text-cyan-200"
                >
                  GitHub <ExternalLink className="h-3 w-3" />
                </a>
              </div>
              {discovery.repository.description && (
                <p className="text-xs text-ink-muted">
                  {discovery.repository.description}
                </p>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {discovery.branches.length > 0 && (
                <div className="flex items-center gap-1.5 rounded-xl border border-border-strong bg-canvas/80 px-2.5 py-1.5">
                  <GitBranch className="h-3.5 w-3.5 text-violet-accent" />
                  <label htmlFor="gh-branch-select" className="sr-only">
                    Branch
                  </label>
                  <select
                    id="gh-branch-select"
                    value={discovery.selected_branch}
                    disabled={discovering || analyzing}
                    onChange={(e) =>
                      void handleDiscover({
                        owner: discovery.repository.owner,
                        repo: discovery.repository.name,
                        branch: e.target.value,
                      })
                    }
                    className="bg-transparent font-mono text-xs text-ink focus:outline-none"
                  >
                    {discovery.branches.map((b) => (
                      <option key={b.name} value={b.name} className="bg-surface">
                        {b.name}
                        {b.is_default ? " (default)" : ""}
                      </option>
                    ))}
                  </select>
                </div>
              )}

              <button
                type="button"
                disabled={discovering || analyzing}
                onClick={() =>
                  void handleDiscover({
                    owner: discovery.repository.owner,
                    repo: discovery.repository.name,
                    branch: discovery.selected_branch,
                  })
                }
                className="inline-flex items-center gap-1.5 rounded-xl border border-border-strong bg-surface-elevated/80 px-3 py-1.5 text-xs font-medium text-ink hover:border-cyan-accent/45 disabled:opacity-55"
              >
                <RefreshCw
                  className={cn("h-3.5 w-3.5", discovering && "animate-spin")}
                />
                Refresh
              </button>
            </div>
          </div>

          {/* Warnings */}
          {discovery.warnings.length > 0 && (
            <div className="space-y-1.5">
              {discovery.warnings.map((w) => (
                <div
                  key={w}
                  role="alert"
                  className="flex items-start gap-2 rounded-xl border border-amber-accent/40 bg-amber-accent/10 px-3.5 py-2.5 text-xs text-amber-100"
                >
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-accent" />
                  <span>{w}</span>
                </div>
              ))}
            </div>
          )}

          {/* Auto-detected consecutive commits */}
          {discovery.auto_comparison && (
            <div className="space-y-2">
              <div className="flex items-center gap-2 text-xs font-medium text-emerald-200">
                <CheckCircle2 className="h-4 w-4 text-emerald-accent" />
                <span>
                  Automatic comparison on{" "}
                  <code className="font-mono text-ink">
                    {discovery.selected_branch}
                  </code>
                  : {discovery.auto_comparison.label}
                </span>
              </div>
              <div className="grid gap-3 md:grid-cols-[1fr_auto_1fr] md:items-center">
                <CommitCard
                  role="Base (Immediate Parent)"
                  commit={discovery.auto_comparison.base_commit}
                  accent="cyan"
                />
                <ArrowRight className="mx-auto h-5 w-5 text-ink-subtle" />
                <CommitCard
                  role="Target (Latest Commit)"
                  commit={discovery.auto_comparison.target_commit}
                  accent="violet"
                />
              </div>
            </div>
          )}

          {/* Merge commit policy (b): explicit parent selection required */}
          {discovery.is_merge_commit && discovery.latest_commit && (
            <div className="space-y-3 rounded-xl border border-amber-accent/35 bg-canvas/60 p-4">
              <div className="flex items-center gap-2 text-xs font-semibold text-amber-200">
                <GitMerge className="h-4 w-4" />
                <span>
                  Merge Commit Detected — Select Explicit Parent Commit to Compare
                </span>
              </div>
              <CommitCard
                role="Target (Merge Commit)"
                commit={discovery.latest_commit}
                accent="violet"
              />
              <div className="grid gap-2 sm:grid-cols-2">
                {discovery.immediate_parents.map((parent, idx) => {
                  const chosen = selectedParentSha === parent.hash;
                  return (
                    <button
                      key={parent.hash}
                      type="button"
                      onClick={() => setSelectedParentSha(parent.hash)}
                      className={cn(
                        "rounded-xl border p-3 text-left transition-colors",
                        chosen
                          ? "border-cyan-accent bg-cyan-accent/15"
                          : "border-border-subtle bg-surface/75 hover:border-cyan-accent/45",
                      )}
                    >
                      <div className="flex items-center justify-between gap-2 text-[10px]">
                        <span className="font-semibold uppercase tracking-wider text-cyan-300">
                          Parent #{idx + 1}
                          {idx === 0 ? " (mainline)" : " (merged branch)"}
                        </span>
                        <span className="font-mono text-ink">
                          {parent.short_hash}
                        </span>
                      </div>
                      <p className="mt-1 truncate text-xs font-medium text-ink">
                        {parent.summary}
                      </p>
                      <p className="mt-0.5 text-[10px] text-ink-muted">
                        {parent.author}
                        {parent.timestamp
                          ? ` · ${formatIsoTime(parent.timestamp)}`
                          : ""}
                      </p>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {/* Initial commit display */}
          {!discovery.is_empty &&
            !discovery.is_merge_commit &&
            !discovery.auto_comparison &&
            discovery.latest_commit && (
              <div className="flex items-start gap-3 rounded-xl border border-border-subtle bg-canvas/55 p-3.5 text-xs text-ink-muted">
                <GitCommitHorizontal className="mt-0.5 h-4 w-4 shrink-0 text-cyan-accent" />
                <div>
                  <span className="font-mono font-semibold text-ink">
                    {discovery.latest_commit.short_hash}
                  </span>{" "}
                  — {discovery.latest_commit.summary} (no parent commit exists
                  yet on this branch).
                </div>
              </div>
            )}

          {/* Options */}
          <div className="grid gap-3 sm:grid-cols-2">
            <label className="flex cursor-pointer items-start gap-3 rounded-xl border border-cyan-accent/30 bg-cyan-accent/5 p-3.5">
              <input
                type="checkbox"
                checked={includeGraph}
                disabled={analyzing}
                onChange={(e) => {
                  const checked = e.target.checked;
                  setIncludeGraph(checked);
                  if (!checked) setIncludeRisk(false);
                }}
                className="mt-1 h-4 w-4 accent-cyan-400"
              />
              <div className="space-y-0.5">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-ink">
                  <GitGraph className="h-3.5 w-3.5 text-cyan-accent" />
                  Include Dependency Graph &amp; Impact
                </div>
                <p className="text-[11px] text-ink-muted">
                  Builds the target-commit call graph and runs reverse BFS.
                </p>
              </div>
            </label>

            <label
              className={cn(
                "flex items-start gap-3 rounded-xl border p-3.5",
                includeGraph
                  ? "cursor-pointer border-amber-accent/30 bg-amber-accent/5"
                  : "cursor-not-allowed border-border-subtle opacity-60",
              )}
            >
              <input
                type="checkbox"
                checked={includeGraph && includeRisk}
                disabled={analyzing || !includeGraph}
                onChange={(e) => setIncludeRisk(e.target.checked)}
                className="mt-1 h-4 w-4 accent-amber-400"
              />
              <div className="space-y-0.5">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-ink">
                  <ShieldAlert className="h-3.5 w-3.5 text-amber-accent" />
                  Include Risk Assessment
                </div>
                <p className="text-[11px] text-ink-muted">
                  Collects 90-day churn &amp; static test-presence heuristics.
                </p>
              </div>
            </label>
          </div>

          {analyzing && discovery.latest_commit && (
            <AnalyzingOverlay
              request={{
                repo_path: discovery.repository.html_url,
                base_ref: (
                  selectedParentSha ||
                  discovery.auto_comparison?.base_commit.hash ||
                  ""
                ).slice(0, 7),
                target_ref: discovery.latest_commit.short_hash,
                include_graph: includeGraph,
                include_risk: includeGraph ? includeRisk : false,
              }}
              onCancel={() => {
                analyzeAbortRef.current?.abort();
                analyzeAbortRef.current = null;
                setAnalyzing(false);
              }}
            />
          )}

          {!analyzing && analyzeError && (
            <ErrorPanel
              error={analyzeError}
              onDismiss={() => setAnalyzeError(null)}
              onRetry={() => void handleAnalyze()}
            />
          )}

          <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border-subtle pt-4">
            <p className="text-xs text-ink-subtle">
              Fetched securely on the server — tokens are never exposed to the
              browser.
            </p>
            <button
              type="button"
              disabled={!canAnalyze || analyzing}
              onClick={() => void handleAnalyze()}
              className="cta-gradient inline-flex items-center gap-2 rounded-xl px-6 py-2.5 text-sm font-semibold text-white disabled:cursor-not-allowed disabled:opacity-55"
            >
              <Play className="h-4 w-4 fill-current" />
              {analyzing ? "Analyzing…" : "Analyze Changes"}
            </button>
          </div>
        </section>
      )}
    </div>
  );
}