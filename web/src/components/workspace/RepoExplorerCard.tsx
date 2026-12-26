import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  FolderGit2,
  GitBranch,
  GitCommitHorizontal,
  RefreshCw,
  SlidersHorizontal,
} from "lucide-react";
import { useState } from "react";
import {
  CommitDropdown,
  formatCommitTime,
} from "@/components/workspace/CommitDropdown";
import { cn } from "@/lib/utils";
import type {
  BranchInfoDto,
  CommitInfoDto,
  RepoDiscoveryResponse,
} from "@/types/api";

interface RepoExplorerCardProps {
  discovery: RepoDiscoveryResponse;
  baseRef: string;
  targetRef: string;
  isRefreshing: boolean;
  isAnalyzing: boolean;
  onRefresh: () => void;
  onSelectBranch: (branch: BranchInfoDto) => void;
  onSelectBaseCommit: (hash: string) => void;
  onSelectTargetCommit: (hash: string) => void;
  onUseSuggested: () => void;
}

export function RepoExplorerCard({
  discovery,
  baseRef,
  targetRef,
  isRefreshing,
  isAnalyzing,
  onRefresh,
  onSelectBranch,
  onSelectBaseCommit,
  onSelectTargetCommit,
  onUseSuggested,
}: RepoExplorerCardProps) {
  const [showManualPicker, setShowManualPicker] = useState(false);

  const selectedBaseCommit = discovery.recent_commits.find(
    (c) => c.hash === baseRef || c.short_hash === baseRef,
  );
  const selectedTargetCommit = discovery.recent_commits.find(
    (c) => c.hash === targetRef || c.short_hash === targetRef,
  );

  const activeBranchValue =
    discovery.branches.find((b) => b.name === discovery.current_branch)?.name ??
    "";

  return (
    <section
      aria-label="Discovered Git repository state"
      className="space-y-4 rounded-2xl border border-cyan-accent/25 bg-canvas/55 p-4 sm:p-5"
    >
      {/* Header: Repo identity + Refresh */}
      <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
        <div className="min-w-0 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-cyan-accent/35 bg-cyan-accent/12 text-cyan-200">
              <FolderGit2 className="h-3.5 w-3.5" />
            </span>
            <h3 className="text-sm font-semibold text-ink sm:text-base">
              {discovery.repo_name}
            </h3>
            {discovery.detached_head ? (
              <span className="rounded-md border border-amber-accent/40 bg-amber-accent/12 px-2 py-0.5 font-mono text-[10px] font-medium text-amber-200">
                Detached HEAD
              </span>
            ) : discovery.current_branch ? (
              <span className="inline-flex items-center gap-1 rounded-md border border-violet-accent/40 bg-violet-accent/12 px-2 py-0.5 font-mono text-[10px] font-medium text-violet-200">
                <GitBranch className="h-3 w-3" />
                {discovery.current_branch}
              </span>
            ) : null}
            <span
              className={cn(
                "inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[10px] font-medium",
                discovery.working_tree_dirty
                  ? "border-amber-accent/40 bg-amber-accent/12 text-amber-200"
                  : "border-emerald-accent/35 bg-emerald-accent/12 text-emerald-200",
              )}
            >
              {discovery.working_tree_dirty ? (
                <>
                  <AlertTriangle className="h-3 w-3" />
                  {discovery.working_tree_changed_count} uncommitted
                </>
              ) : (
                <>
                  <CheckCircle2 className="h-3 w-3" />
                  Clean working tree
                </>
              )}
            </span>
          </div>
          <p className="truncate font-mono text-[11px] text-ink-muted">
            {discovery.repo_path}
          </p>
        </div>

        <button
          type="button"
          disabled={isRefreshing || isAnalyzing}
          onClick={onRefresh}
          className="inline-flex shrink-0 items-center gap-1.5 rounded-xl border border-border-strong bg-surface-elevated/80 px-3 py-1.5 text-xs font-medium text-ink transition-colors hover:border-cyan-accent/50 disabled:opacity-55"
        >
          <RefreshCw
            className={cn("h-3.5 w-3.5", isRefreshing && "animate-spin")}
          />
          {isRefreshing ? "Refreshing…" : "Refresh Repository"}
        </button>
      </div>

      {/* Warnings (empty repo, initial commit, detached HEAD, merge commit, dirty tree) */}
      {discovery.warnings.length > 0 && (
        <div className="space-y-1.5">
          {discovery.warnings.map((w) => (
            <div
              key={w}
              className="flex items-start gap-2 rounded-xl border border-amber-accent/35 bg-amber-accent/10 px-3 py-2 text-xs text-amber-100"
            >
              <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-accent" />
              <span>{w}</span>
            </div>
          ))}
        </div>
      )}

      {/* HEAD & Branch Selector Row */}
      {!discovery.is_empty && (
        <div className="grid gap-3 md:grid-cols-2">
          {/* Current HEAD card */}
          {discovery.head_commit && (
            <div className="rounded-xl border border-border-subtle bg-surface/75 p-3">
              <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                Current HEAD
              </div>
              <div className="mt-1 flex items-center gap-2">
                <GitCommitHorizontal className="h-3.5 w-3.5 shrink-0 text-emerald-accent" />
                <span className="rounded bg-canvas px-1.5 py-0.5 font-mono text-[11px] font-semibold text-emerald-200">
                  {discovery.head_commit.short_hash}
                </span>
                <span
                  className="truncate text-xs font-medium text-ink"
                  title={discovery.head_commit.summary}
                >
                  {discovery.head_commit.summary}
                </span>
              </div>
              <div className="mt-1 text-[10px] text-ink-subtle">
                {discovery.head_commit.author} ·{" "}
                {formatCommitTime(discovery.head_commit.timestamp)}
              </div>
            </div>
          )}

          {/* Local branch selector */}
          <div className="rounded-xl border border-border-subtle bg-surface/75 p-3">
            <label
              htmlFor="branch-selector"
              className="block text-[10px] font-semibold uppercase tracking-wider text-ink-subtle"
            >
              Local Branches ({discovery.branches.length})
            </label>
            {discovery.branches.length === 0 ? (
              <p className="mt-1.5 text-xs text-ink-muted">
                No local branches found.
              </p>
            ) : (
              <select
                id="branch-selector"
                value={activeBranchValue}
                disabled={isAnalyzing}
                onChange={(e) => {
                  const found = discovery.branches.find(
                    (b) => b.name === e.target.value,
                  );
                  if (found) onSelectBranch(found);
                }}
                className="mt-1.5 w-full rounded-lg border border-border-strong bg-canvas/90 px-2.5 py-1.5 font-mono text-xs text-ink focus:border-violet-accent/55 focus:outline-none"
              >
                {discovery.detached_head && (
                  <option value="">(Detached HEAD)</option>
                )}
                {discovery.branches.map((b) => (
                  <option key={b.name} value={b.name}>
                    {b.name} ({b.head_short_hash}){b.is_head ? " · HEAD" : ""}
                  </option>
                ))}
              </select>
            )}
          </div>
        </div>
      )}

      {/* Automatic Comparison Suggestion */}
      {discovery.suggested_comparison && (
        <div className="flex flex-col gap-2.5 rounded-xl border border-cyan-accent/30 bg-gradient-to-r from-cyan-accent/10 via-surface/80 to-violet-accent/10 p-3.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="min-w-0 space-y-1">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-cyan-300">
              Recommended Comparison · {discovery.suggested_comparison.label}
            </div>
            <div className="flex flex-wrap items-center gap-1.5 text-xs">
              <span className="rounded bg-canvas/85 px-1.5 py-0.5 font-mono text-[11px] text-cyan-200">
                {discovery.suggested_comparison.base_short_hash}
              </span>
              <span className="max-w-[190px] truncate text-ink-secondary">
                {discovery.suggested_comparison.base_summary}
              </span>
              <ArrowRight className="h-3.5 w-3.5 shrink-0 text-ink-subtle" />
              <span className="rounded bg-canvas/85 px-1.5 py-0.5 font-mono text-[11px] text-violet-200">
                {discovery.suggested_comparison.target_short_hash}
              </span>
              <span className="max-w-[190px] truncate font-medium text-ink">
                {discovery.suggested_comparison.target_summary}
              </span>
            </div>
          </div>
          <button
            type="button"
            disabled={isAnalyzing}
            onClick={onUseSuggested}
            className="shrink-0 rounded-lg border border-cyan-accent/45 bg-cyan-accent/15 px-3 py-1.5 text-[11px] font-semibold text-cyan-100 transition-colors hover:bg-cyan-accent/25 disabled:opacity-55"
          >
            Use Recommended
          </button>
        </div>
      )}

      {/* Selected Comparison Summary + Advanced Manual Commit Picker */}
      {!discovery.is_empty && discovery.recent_commits.length > 0 && (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-1.5 text-xs text-ink-muted">
              <span>Selected:</span>
              <code className="rounded bg-surface px-1.5 py-0.5 font-mono text-[11px] text-cyan-200">
                {selectedBaseCommit?.short_hash ??
                  (baseRef ? baseRef.slice(0, 7) : "(none)")}
              </code>
              <ArrowRight className="h-3 w-3 text-ink-subtle" />
              <code className="rounded bg-surface px-1.5 py-0.5 font-mono text-[11px] text-violet-200">
                {selectedTargetCommit?.short_hash ??
                  (targetRef ? targetRef.slice(0, 7) : "(none)")}
              </code>
            </div>

            <button
              type="button"
              onClick={() => setShowManualPicker((v) => !v)}
              className="inline-flex items-center gap-1.5 rounded-lg border border-border-subtle bg-surface/80 px-2.5 py-1 text-[11px] font-medium text-ink-secondary transition-colors hover:border-border-strong hover:text-ink"
            >
              <SlidersHorizontal className="h-3 w-3" />
              <span>
                {showManualPicker ? "Hide commit picker" : "Choose custom commits"}
              </span>
              {showManualPicker ? (
                <ChevronUp className="h-3 w-3" />
              ) : (
                <ChevronDown className="h-3 w-3" />
              )}
            </button>
          </div>

          {showManualPicker && (
            <div className="grid gap-3 rounded-xl border border-border-subtle bg-surface/65 p-3.5 sm:grid-cols-2">
              <CommitDropdown
                id="base-commit-select"
                label="Base Commit (older)"
                commits={discovery.recent_commits}
                selectedHash={selectedBaseCommit?.hash ?? baseRef}
                headHash={discovery.head_commit?.hash}
                disabled={isAnalyzing}
                onSelect={(c: CommitInfoDto) => onSelectBaseCommit(c.hash)}
              />
              <CommitDropdown
                id="target-commit-select"
                label="Target Commit (newer)"
                commits={discovery.recent_commits}
                selectedHash={selectedTargetCommit?.hash ?? targetRef}
                headHash={discovery.head_commit?.hash}
                disabled={isAnalyzing}
                onSelect={(c: CommitInfoDto) => onSelectTargetCommit(c.hash)}
              />
            </div>
          )}

          {/* Latest commits timeline */}
          <div className="space-y-2">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
              Recent Commits ({discovery.recent_commits.length})
            </div>
            <ul className="max-h-56 space-y-1.5 overflow-y-auto pr-1">
              {discovery.recent_commits.slice(0, 12).map((commit) => {
                const isBase =
                  baseRef === commit.hash || baseRef === commit.short_hash;
                const isTarget =
                  targetRef === commit.hash || targetRef === commit.short_hash;
                const isHead =
                  discovery.head_commit?.hash === commit.hash;
                return (
                  <li
                    key={commit.hash}
                    className={cn(
                      "flex flex-col gap-2 rounded-xl border px-3 py-2 text-xs transition-colors sm:flex-row sm:items-center sm:justify-between",
                      isBase
                        ? "border-cyan-accent/40 bg-cyan-accent/8"
                        : isTarget
                          ? "border-violet-accent/40 bg-violet-accent/8"
                          : "border-border-subtle bg-surface/55",
                    )}
                  >
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="font-mono text-[10.5px] font-semibold text-cyan-300">
                          {commit.short_hash}
                        </span>
                        {isHead && (
                          <span className="rounded bg-emerald-accent/15 px-1.5 py-0.5 font-mono text-[9px] text-emerald-200">
                            HEAD
                          </span>
                        )}
                        {commit.is_merge && (
                          <span className="rounded bg-violet-accent/15 px-1.5 py-0.5 font-mono text-[9px] text-violet-200">
                            merge
                          </span>
                        )}
                        {commit.is_initial && (
                          <span className="rounded bg-amber-accent/15 px-1.5 py-0.5 font-mono text-[9px] text-amber-200">
                            initial
                          </span>
                        )}
                        <span
                          className="truncate font-medium text-ink"
                          title={commit.summary}
                        >
                          {commit.summary}
                        </span>
                      </div>
                      <p className="text-[10px] text-ink-subtle">
                        {commit.author} · {formatCommitTime(commit.timestamp)}
                      </p>
                    </div>
                    <div className="flex shrink-0 items-center gap-1">
                      <button
                        type="button"
                        disabled={isAnalyzing}
                        onClick={() => onSelectBaseCommit(commit.hash)}
                        className={cn(
                          "rounded-md border px-2 py-0.5 text-[10px] font-medium transition-colors",
                          isBase
                            ? "border-cyan-accent/60 bg-cyan-accent/20 text-cyan-100"
                            : "border-border-subtle bg-canvas/70 text-ink-muted hover:text-ink",
                        )}
                      >
                        Base
                      </button>
                      <button
                        type="button"
                        disabled={isAnalyzing}
                        onClick={() => onSelectTargetCommit(commit.hash)}
                        className={cn(
                          "rounded-md border px-2 py-0.5 text-[10px] font-medium transition-colors",
                          isTarget
                            ? "border-violet-accent/60 bg-violet-accent/20 text-violet-100"
                            : "border-border-subtle bg-canvas/70 text-ink-muted hover:text-ink",
                        )}
                      >
                        Target
                      </button>
                    </div>
                  </li>
                );
              })}
            </ul>
          </div>
        </div>
      )}
    </section>
  );
}