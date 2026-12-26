import { Check, ChevronDown, GitCommitHorizontal, Search } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { cn } from "@/lib/utils";
import type { CommitInfoDto } from "@/types/api";

interface CommitDropdownProps {
  id: string;
  label: string;
  commits: CommitInfoDto[];
  selectedHash: string;
  headHash?: string | null;
  disabled?: boolean;
  onSelect: (commit: CommitInfoDto) => void;
}

export function formatCommitTime(unixSeconds: number): string {
  const date = new Date(unixSeconds * 1000);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function CommitDropdown({
  id,
  label,
  commits,
  selectedHash,
  headHash,
  disabled = false,
  onSelect,
}: CommitDropdownProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const containerRef = useRef<HTMLDivElement | null>(null);

  const selected = useMemo(
    () => commits.find((c) => c.hash === selectedHash) ?? null,
    [commits, selectedHash],
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return commits;
    return commits.filter(
      (c) =>
        c.hash.toLowerCase().includes(q) ||
        c.short_hash.toLowerCase().includes(q) ||
        c.summary.toLowerCase().includes(q) ||
        c.author.toLowerCase().includes(q),
    );
  }, [commits, query]);

  useEffect(() => {
    if (!open) return;
    const onMouseDown = (e: MouseEvent) => {
      if (
        containerRef.current &&
        !containerRef.current.contains(e.target as Node)
      ) {
        setOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", onMouseDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onMouseDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  return (
    <div ref={containerRef} className="relative space-y-1.5">
      <label htmlFor={id} className="text-xs font-medium text-ink-muted">
        {label}
      </label>

      <button
        id={id}
        type="button"
        disabled={disabled || commits.length === 0}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className={cn(
          "flex w-full items-center justify-between gap-2 rounded-xl border border-border-strong bg-canvas/90 px-3.5 py-2.5 text-left text-xs transition-colors hover:border-cyan-accent/50 disabled:cursor-not-allowed disabled:opacity-55",
          open && "border-cyan-accent/60 ring-2 ring-cyan-accent/20",
        )}
      >
        {selected ? (
          <div className="flex min-w-0 items-center gap-2">
            <span className="shrink-0 rounded bg-surface-elevated px-1.5 py-0.5 font-mono text-[10px] font-semibold text-cyan-300">
              {selected.short_hash}
            </span>
            <span className="truncate font-medium text-ink">
              {selected.summary}
            </span>
          </div>
        ) : (
          <span className="text-ink-subtle">Select commit…</span>
        )}
        <ChevronDown
          className={cn(
            "h-4 w-4 shrink-0 text-ink-subtle transition-transform",
            open && "rotate-180",
          )}
        />
      </button>

      {open && (
        <div
          role="listbox"
          aria-label={label}
          className="absolute left-0 right-0 z-40 mt-1 overflow-hidden rounded-xl border border-border-strong bg-surface shadow-2xl"
        >
          <div className="border-b border-border-subtle p-2">
            <div className="relative">
              <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Search message, hash, or author…"
                autoFocus
                className="w-full rounded-lg border border-border-subtle bg-canvas/90 py-1.5 pl-8 pr-2.5 text-xs text-ink placeholder:text-ink-subtle focus:border-cyan-accent/55 focus:outline-none"
              />
            </div>
          </div>

          <ul className="max-h-64 overflow-y-auto p-1">
            {filtered.length === 0 ? (
              <li className="px-3 py-4 text-center text-xs text-ink-muted">
                No commits match “{query}”.
              </li>
            ) : (
              filtered.map((commit) => {
                const isSelected = commit.hash === selectedHash;
                const isHead = headHash && commit.hash === headHash;
                return (
                  <li key={commit.hash}>
                    <button
                      type="button"
                      role="option"
                      aria-selected={isSelected}
                      onClick={() => {
                        onSelect(commit);
                        setOpen(false);
                        setQuery("");
                      }}
                      className={cn(
                        "flex w-full items-start justify-between gap-2 rounded-lg px-2.5 py-2 text-left transition-colors",
                        isSelected
                          ? "bg-cyan-accent/15 text-cyan-100"
                          : "hover:bg-surface-elevated text-ink-secondary",
                      )}
                    >
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <GitCommitHorizontal className="h-3 w-3 shrink-0 text-cyan-accent" />
                          <span className="font-mono text-[10px] font-semibold text-cyan-300">
                            {commit.short_hash}
                          </span>
                          {isHead && (
                            <span className="rounded bg-emerald-accent/15 px-1 py-0.5 font-mono text-[9px] font-medium text-emerald-200">
                              HEAD
                            </span>
                          )}
                          {commit.is_merge && (
                            <span className="rounded bg-violet-accent/15 px-1 py-0.5 font-mono text-[9px] font-medium text-violet-200">
                              merge
                            </span>
                          )}
                          {commit.is_initial && (
                            <span className="rounded bg-amber-accent/15 px-1 py-0.5 font-mono text-[9px] font-medium text-amber-200">
                              initial
                            </span>
                          )}
                        </div>
                        <p className="truncate text-xs font-medium text-ink">
                          {commit.summary}
                        </p>
                        <p className="truncate text-[10px] text-ink-subtle">
                          {commit.author} · {formatCommitTime(commit.timestamp)}
                        </p>
                      </div>
                      {isSelected && (
                        <Check className="mt-1 h-3.5 w-3.5 shrink-0 text-cyan-accent" />
                      )}
                    </button>
                  </li>
                );
              })
            )}
          </ul>
        </div>
      )}
    </div>
  );
}