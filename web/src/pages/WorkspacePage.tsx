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
        "rounded-xl border p-4 shadow-xs transition-all duration-150 hover:-translate-y-0.5 hover:shadow-sm",
        accent === "cyan"
          ? "border-cyan-200 bg-gradient-to-br from-cyan-50/90 to-white"
          : "border-indigo-200 bg-gradient-to-br from-indigo-50/90 to-white",
      )}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span
          className={cn(
            "text-[10px] font-bold uppercase tracking-wider",
            accent === "cyan" ? "text-teal-700" : "text-indigo-700",
          )}
        >
          {role}
        </span>
        <span
          className={cn(
            "rounded-md border px-2 py-0.5 font-mono text-[10.5px] font-semibold",
            accent === "cyan"
              ? "border-cyan-200 bg-white text-cyan-900"
              : "border-indigo-200 bg-white text-indigo-900",
          )}
        >
          {commit.short_hash}
        </span>
      </div>
      <p
        className="mt-2 truncate text-xs font-semibold text-ink"
        title={commit.summary}
      >
        {commit.summary}
      </p>
      <p className="mt-1 text-[11px] text-ink-muted">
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
    if (analyzing || !discovery || !discovery.latest_commit) return;
    const baseSha = discovery.is_merge_commit
      ? selectedParentSha
      : discovery.auto_comparison?.base_commit.hash ?? "";
    if (!baseSha) return;

    analyzeAbortRef.current?.abort();
    const controller = new AbortController();
    analyzeAbortRef.current = controller;

    const githubMeta = {
      owner: discovery.repository.owner,
      repo: discovery.repository.name,
      branch: discovery.selected_branch,
      base_sha: baseSha,
      target_sha: discovery.latest_commit.hash,
    };

    setAnalyzing(true);
    setAnalyzeError(null);
    try {
      const result = await analyzeGitHubRepo(
        {
          ...githubMeta,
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
        githubMeta,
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

  const [showOAuthHelp, setShowOAuthHelp] = useState(false);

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
    <div className="mx-auto max-w-4xl space-y-6">
      {/* Polished 3-step workflow bar */}
      <div className="surface-card cl-stagger-1 flex flex-wrap items-center justify-between gap-3 rounded-2xl px-5 py-3.5 text-xs">
        <div className="flex items-center gap-2.5 font-semibold text-indigo-900">
          <span className="flex h-6 w-6 items-center justify-center rounded-full bg-gradient-to-br from-indigo-700 to-violet-600 font-mono text-[10.5px] font-bold text-white shadow-xs">
            1
          </span>
          <span>Select repository</span>
        </div>
        <span className="hidden h-px flex-1 bg-gradient-to-r from-violet-300 to-indigo-100 sm:block" />
        <div
          className={cn(
            "flex items-center gap-2.5 font-semibold transition-colors",
            discovery ? "text-indigo-900" : "text-ink-subtle",
          )}
        >
          <span
            className={cn(
              "flex h-6 w-6 items-center justify-center rounded-full font-mono text-[10.5px] font-bold transition-all",
              discovery
                ? "bg-gradient-to-br from-teal-600 to-cyan-600 text-white shadow-xs"
                : "border border-border-strong bg-white text-ink-subtle",
            )}
          >
            2
          </span>
          <span>Review commit pair</span>
        </div>
        <span className="hidden h-px flex-1 bg-gradient-to-r from-indigo-100 to-transparent sm:block" />
        <div className="flex items-center gap-2.5 font-semibold text-ink-subtle">
          <span className="flex h-6 w-6 items-center justify-center rounded-full border border-border-strong bg-white font-mono text-[10.5px] font-bold text-ink-subtle">
            3
          </span>
          <span>Inspect risk &amp; impact</span>
        </div>
      </div>

      {/* Unified Primary Repository Card */}
      <section className="surface-card cl-stagger-2 overflow-hidden rounded-2xl">
        <div className="hero-brand-card px-6 py-5 sm:px-7">
          <div className="relative z-10 flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
            <div className="space-y-1">
              <span className="inline-flex items-center gap-1.5 rounded-full border border-white/20 bg-white/10 px-2.5 py-0.5 text-[10.5px] font-semibold uppercase tracking-wider text-white/90">
                <Globe className="h-3 w-3 text-cyan-200" />
                GitHub Snapshot Analysis
              </span>
              <h2 className="pt-1 text-xl font-bold tracking-tight text-white sm:text-2xl">
                Analyze a GitHub Repository
              </h2>
              <p className="max-w-xl text-sm text-indigo-100/90">
                Paste any public repository URL or connect GitHub to inspect
                the latest commit pair automatically.
              </p>
            </div>

            <div className="shrink-0">
              {statusLoading ? (
                <span className="inline-flex rounded-lg border border-white/20 bg-white/10 px-3 py-1.5 text-xs text-white/85">
                  Checking GitHub…
                </span>
              ) : ghStatus?.connected && ghStatus.user ? (
                <div className="flex items-center gap-2 rounded-xl border border-emerald-300/40 bg-emerald-500/20 px-3 py-1.5 backdrop-blur-xs">
                  {ghStatus.user.avatar_url && (
                    <img
                      src={ghStatus.user.avatar_url}
                      alt={ghStatus.user.login}
                      className="h-5 w-5 rounded-full ring-1 ring-white/40"
                    />
                  )}
                  <span className="font-mono text-xs font-semibold text-white">
                    @{ghStatus.user.login}
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleLogout()}
                    className="inline-flex items-center gap-1 rounded-md bg-white/15 px-2 py-0.5 text-[11px] font-medium text-white hover:bg-white/25"
                  >
                    <LogOut className="h-3 w-3" />
                    Disconnect
                  </button>
                </div>
              ) : ghStatus?.oauth_configured ? (
                <a
                  href="/api/github/auth/start"
                  className="inline-flex items-center gap-2 rounded-xl bg-white px-3.5 py-2 text-xs font-semibold text-indigo-900 shadow-sm transition-transform hover:-translate-y-0.5"
                >
                  <Globe className="h-3.5 w-3.5" />
                  Connect GitHub
                </a>
              ) : (
                <button
                  type="button"
                  onClick={() => setShowOAuthHelp((v) => !v)}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-white/25 bg-white/12 px-2.5 py-1.5 text-xs font-medium text-white/95 backdrop-blur-xs transition-colors hover:bg-white/20"
                >
                  <Lock className="h-3 w-3 text-cyan-200" />
                  OAuth not configured (public URLs active)
                </button>
              )}
            </div>
          </div>
        </div>

        <div className="p-6 sm:p-7">
          {oauthBannerError && (
            <div className="mb-4 flex items-center gap-2 rounded-xl border border-red-200 bg-red-50 px-3.5 py-2.5 text-xs text-red-800">
              <AlertTriangle className="h-4 w-4 shrink-0 text-red-600" />
              <span>{oauthBannerError}</span>
            </div>
          )}

          {showOAuthHelp && ghStatus && !ghStatus.oauth_configured && (
            <div className="mb-4 flex items-start gap-2.5 rounded-xl border border-indigo-200 bg-indigo-50/70 px-3.5 py-3 text-xs leading-relaxed text-indigo-950">
              <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-indigo-600" />
              <span>
                {ghStatus.oauth_config_error ? (
                  ghStatus.oauth_config_error
                ) : (
                  <>
                    Optional private-repo access: configure{" "}
                    <code className="rounded bg-white px-1 py-0.5 font-mono text-[11px] text-indigo-900 ring-1 ring-indigo-200">
                      GITHUB_CLIENT_ID
                    </code>
                    ,{" "}
                    <code className="rounded bg-white px-1 py-0.5 font-mono text-[11px] text-indigo-900 ring-1 ring-indigo-200">
                      GITHUB_CLIENT_SECRET
                    </code>
                    , and{" "}
                    <code className="rounded bg-white px-1 py-0.5 font-mono text-[11px] text-indigo-900 ring-1 ring-indigo-200">
                      GITHUB_OAUTH_REDIRECT_URI
                    </code>{" "}
                    (ending in{" "}
                    <code className="font-mono text-[11px] text-indigo-900">
                      /api/github/callback
                    </code>
                    ) on the backend server.
                  </>
                )}
              </span>
            </div>
          )}

          {/* Primary URL Input Form */}
          <div className="space-y-3">
            <label
              htmlFor="github-repo-url"
              className="block text-xs font-semibold uppercase tracking-wider text-indigo-900/80"
            >
              Public GitHub repository URL
            </label>
            <form
              onSubmit={handleUrlSubmit}
              className="flex flex-col gap-2.5 sm:flex-row"
            >
              <div className="relative flex-1">
                <Search className="pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2 text-indigo-400" />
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
                  className="w-full rounded-xl border border-border-strong bg-white py-2.5 pl-10 pr-3.5 font-mono text-sm text-ink shadow-xs placeholder:text-ink-subtle focus:border-violet-600 focus:outline-none focus:ring-4 focus:ring-violet-500/12"
                  autoComplete="off"
                  spellCheck={false}
                />
              </div>
              <button
                type="submit"
                disabled={discovering || analyzing}
                className="cta-gradient inline-flex shrink-0 items-center justify-center gap-2 rounded-xl px-5 py-2.5 text-sm font-semibold disabled:opacity-55"
              >
                <Search className="h-4 w-4" />
                {discovering ? "Loading…" : "Load Repository"}
              </button>
            </form>

            <div className="flex flex-wrap items-center gap-2 pt-1 text-xs">
              <span className="font-medium text-ink-subtle">Quick try:</span>
              <button
                type="button"
                disabled={discovering || analyzing}
                onClick={() =>
                  void handleDiscover({
                    repo_url: "https://github.com/sindhujamerugu/ChangeLens",
                  })
                }
                className="rounded-lg border border-indigo-200 bg-indigo-50/80 px-2.5 py-1 font-mono text-[11px] font-medium text-indigo-800 transition-all hover:-translate-y-0.5 hover:border-indigo-300 hover:bg-indigo-100/80"
              >
                Load sindhujamerugu/ChangeLens
              </button>
              {recentGitHubUrls.slice(0, 4).map((r) => (
                <button
                  key={r.path}
                  type="button"
                  disabled={discovering || analyzing}
                  onClick={() => void handleDiscover({ repo_url: r.path })}
                  className="rounded-lg border border-teal-200/80 bg-teal-50/60 px-2.5 py-1 font-mono text-[11px] font-medium text-teal-800 transition-all hover:-translate-y-0.5 hover:border-teal-300 hover:bg-teal-100/70"
                >
                  {r.path.replace("https://github.com/", "")}
                </button>
              ))}
            </div>
          </div>

          {discoverError && (
            <div className="mt-4">
              <ErrorPanel
                error={discoverError}
                onDismiss={() => setDiscoverError(null)}
                onRetry={() =>
                  repoUrl.trim()
                    ? void handleDiscover({ repo_url: repoUrl.trim() })
                    : undefined
                }
              />
            </div>
          )}
        </div>
      </section>

      {/* Capability cards when idle */}
      {!discovery && !ghStatus?.connected && (
        <div className="cl-stagger-3 grid gap-4 sm:grid-cols-3">
          <div className="surface-card card-interactive rounded-2xl p-5">
            <div className="flex h-9 w-9 items-center justify-center rounded-xl border border-teal-200 bg-gradient-to-br from-teal-50 to-cyan-50 text-teal-700">
              <GitBranch className="h-4 w-4" />
            </div>
            <div className="mt-3 text-sm font-semibold text-ink">
              Multi-language static analysis
            </div>
            <p className="mt-1.5 text-xs leading-relaxed text-ink-muted">
              Parses Rust, JavaScript, JSX, TypeScript, and TSX directly from
              committed Git objects.
            </p>
          </div>
          <div className="surface-card card-interactive rounded-2xl p-5">
            <div className="flex h-9 w-9 items-center justify-center rounded-xl border border-indigo-200 bg-gradient-to-br from-indigo-50 to-violet-50 text-indigo-700">
              <GitGraph className="h-4 w-4" />
            </div>
            <div className="mt-3 text-sm font-semibold text-ink">
              Verified impact graph
            </div>
            <p className="mt-1.5 text-xs leading-relaxed text-ink-muted">
              Traces direct and indirect callers with exact line/column
              evidence — never guessing unresolved calls.
            </p>
          </div>
          <div className="surface-card card-interactive rounded-2xl p-5">
            <div className="flex h-9 w-9 items-center justify-center rounded-xl border border-emerald-200 bg-gradient-to-br from-emerald-50 to-teal-50 text-emerald-700">
              <ShieldAlert className="h-4 w-4" />
            </div>
            <div className="mt-3 text-sm font-semibold text-ink">
              Risk &amp; confidence separated
            </div>
            <p className="mt-1.5 text-xs leading-relaxed text-ink-muted">
              Reports heuristic risk alongside independent analysis confidence,
              coverage, and unsupported files.
            </p>
          </div>
        </div>
      )}

      {/* 2. Connected Repository Picker (when signed in) */}
      {ghStatus?.connected && (
        <section className="surface-card space-y-3 rounded-xl p-5 sm:p-6">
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
                className="w-full rounded-lg border border-border-subtle bg-white py-1.5 pl-9 pr-3 text-xs text-ink placeholder:text-ink-subtle focus:border-zinc-900 focus:outline-none"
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
                    "rounded-lg border p-3 text-left transition-colors hover:border-zinc-400",
                    discovery?.repository.full_name === r.full_name
                      ? "border-zinc-900 bg-zinc-50"
                      : "border-border-subtle bg-white",
                  )}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate font-mono text-xs font-semibold text-ink">
                      {r.full_name}
                    </span>
                    {r.private ? (
                      <Lock className="h-3 w-3 shrink-0 text-amber-600" />
                    ) : (
                      <Globe className="h-3 w-3 shrink-0 text-zinc-400" />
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
                className="rounded-md border border-border-subtle bg-white px-2.5 py-1 text-ink-secondary disabled:opacity-40"
              >
                Previous
              </button>
              <span className="font-mono text-ink-muted">Page {repoPage}</span>
              <button
                type="button"
                disabled={!repoHasNext || reposLoading}
                onClick={() => setRepoPage((p) => p + 1)}
                className="rounded-md border border-border-subtle bg-white px-2.5 py-1 text-ink-secondary disabled:opacity-40"
              >
                Next
              </button>
            </div>
          )}
        </section>
      )}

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
                  <span className="rounded-md border border-cyan-accent/30 bg-cyan-accent/10 px-2 py-0.5 text-[10px] text-sky-800">
                    {discovery.repository.language}
                  </span>
                )}
                <a
                  href={discovery.repository.html_url}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1 text-[11px] text-sky-700 hover:text-sky-800"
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
                  className="flex items-start gap-2 rounded-xl border border-amber-accent/40 bg-amber-accent/10 px-3.5 py-2.5 text-xs text-amber-900"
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
              <div className="flex items-center gap-2 text-xs font-medium text-emerald-800">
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
              <div className="flex items-center gap-2 text-xs font-semibold text-amber-800">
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
                        <span className="font-semibold uppercase tracking-wider text-sky-700">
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
            <label className="flex cursor-pointer items-start gap-3 rounded-xl border border-teal-200 bg-gradient-to-br from-teal-50/75 to-white p-4 transition-colors hover:border-teal-300">
              <input
                type="checkbox"
                checked={includeGraph}
                disabled={analyzing}
                onChange={(e) => {
                  const checked = e.target.checked;
                  setIncludeGraph(checked);
                  if (!checked) setIncludeRisk(false);
                }}
                className="mt-1 h-4 w-4 accent-teal-600"
              />
              <div className="space-y-0.5">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-teal-950">
                  <GitGraph className="h-3.5 w-3.5 text-teal-600" />
                  Include Dependency Graph &amp; Impact
                </div>
                <p className="text-[11px] text-ink-muted">
                  Builds the target-commit call graph and runs reverse BFS.
                </p>
              </div>
            </label>

            <label
              className={cn(
                "flex items-start gap-3 rounded-xl border p-4 transition-colors",
                includeGraph
                  ? "cursor-pointer border-indigo-200 bg-gradient-to-br from-indigo-50/75 to-white hover:border-indigo-300"
                  : "cursor-not-allowed border-border-subtle bg-canvas/50 opacity-60",
              )}
            >
              <input
                type="checkbox"
                checked={includeGraph && includeRisk}
                disabled={analyzing || !includeGraph}
                onChange={(e) => setIncludeRisk(e.target.checked)}
                className="mt-1 h-4 w-4 accent-indigo-600"
              />
              <div className="space-y-0.5">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-indigo-950">
                  <ShieldAlert className="h-3.5 w-3.5 text-indigo-600" />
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