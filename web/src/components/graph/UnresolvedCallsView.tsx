import { AlertTriangle, FileCode2, Search } from "lucide-react";
import { useMemo, useState } from "react";
import { Pagination } from "@/components/shared/Pagination";
import {
  classifyUnresolvedCall,
  type UnresolvedCategory,
} from "@/lib/graph-builder";
import { cn, getSymbolIdentityKey } from "@/lib/utils";
import type { UnresolvedCallDto } from "@/types/api";
import type { SelectedEvidence } from "@/types/evidence";

interface UnresolvedCallsViewProps {
  unresolvedCalls: UnresolvedCallDto[];
  searchQuery: string;
  onSearchChange: (q: string) => void;
  onOpenEvidence: (evidence: SelectedEvidence) => void;
}

const PAGE_SIZE = 25;

export function UnresolvedCallsView({
  unresolvedCalls,
  searchQuery,
  onSearchChange,
  onOpenEvidence,
}: UnresolvedCallsViewProps) {
  const [categoryFilter, setCategoryFilter] = useState<
    UnresolvedCategory | "ALL"
  >("ALL");
  const [reasonFilter, setReasonFilter] = useState<string>("ALL");
  const [kindFilter, setKindFilter] = useState<string>("ALL");
  const [page, setPage] = useState(0);

  const annotated = useMemo(
    () =>
      unresolvedCalls.map((u) => ({
        item: u,
        category: classifyUnresolvedCall(u),
      })),
    [unresolvedCalls],
  );

  const categoryCounts = useMemo(() => {
    const counts = new Map<UnresolvedCategory, number>();
    for (const a of annotated) {
      counts.set(a.category, (counts.get(a.category) ?? 0) + 1);
    }
    return Array.from(counts.entries()).sort((a, b) => b[1] - a[1]);
  }, [annotated]);

  const topReasons = useMemo(() => {
    const counts = new Map<string, number>();
    for (const u of unresolvedCalls) {
      counts.set(u.reason, (counts.get(u.reason) ?? 0) + 1);
    }
    return Array.from(counts.entries())
      .sort((a, b) => b[1] - a[1])
      .slice(0, 6);
  }, [unresolvedCalls]);

  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return annotated.filter(({ item: u, category }) => {
      if (categoryFilter !== "ALL" && category !== categoryFilter) return false;
      if (reasonFilter !== "ALL" && u.reason !== reasonFilter) return false;
      if (kindFilter !== "ALL" && u.call_kind !== kindFilter) return false;
      if (!q) return true;
      const target =
        u.path_prefix.length > 0
          ? `${u.path_prefix.join("::")}::${u.callee_name}`
          : u.callee_name;
      return (
        u.caller.display.toLowerCase().includes(q) ||
        target.toLowerCase().includes(q) ||
        u.reason.toLowerCase().includes(q) ||
        category.toLowerCase().includes(q) ||
        u.call_site.file.toLowerCase().includes(q)
      );
    });
  }, [annotated, categoryFilter, kindFilter, reasonFilter, searchQuery]);

  const slice = filtered.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE);

  return (
    <section
      aria-label="Unresolved calls list"
      className="surface-card space-y-4 rounded-2xl p-5"
    >
      {/* Honesty notice */}
      <div
        role="alert"
        className="flex items-start gap-3 rounded-xl border border-amber-accent/40 bg-amber-accent/10 px-4 py-3 text-xs leading-relaxed text-amber-100"
      >
        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-accent" />
        <div>
          <p className="font-semibold">
            {unresolvedCalls.length.toLocaleString()} unresolved{" "}
            {unresolvedCalls.length === 1 ? "call" : "calls"} kept separate from
            confirmed dependencies
          </p>
          <p className="mt-0.5 opacity-90">
            Static analysis could not conservatively resolve these call sites.
            Categories below explain why (most are non-<code>self</code> method
            calls, std/external libraries, closures, or conservative binding
            scopes). ChangeLens never draws fabricated dependency edges for them
            and never suppresses this count.
          </p>
        </div>
      </div>

      {/* Category classification strip */}
      {categoryCounts.length > 0 && (
        <div className="space-y-1.5">
          <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
            Classification Breakdown
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onClick={() => {
                setCategoryFilter("ALL");
                setPage(0);
              }}
              className={cn(
                "rounded-full border px-2.5 py-1 text-[10px] font-medium transition-colors",
                categoryFilter === "ALL"
                  ? "border-cyan-accent/50 bg-cyan-accent/15 text-cyan-100"
                  : "border-border-subtle bg-canvas/50 text-ink-muted hover:text-ink",
              )}
            >
              All categories ({unresolvedCalls.length.toLocaleString()})
            </button>
            {categoryCounts.map(([category, count]) => (
              <button
                key={category}
                type="button"
                onClick={() => {
                  setCategoryFilter(category);
                  setPage(0);
                }}
                className={cn(
                  "rounded-full border px-2.5 py-1 text-[10px] font-medium transition-colors",
                  categoryFilter === category
                    ? "border-amber-accent/55 bg-amber-accent/18 text-amber-100"
                    : "border-border-subtle bg-canvas/50 text-ink-muted hover:text-ink-secondary",
                )}
              >
                {category}{" "}
                <span className="font-mono opacity-80">
                  ({count.toLocaleString()})
                </span>
              </button>
            ))}
          </div>
        </div>
      )}

      {/* Search & raw reason/kind filters */}
      <div className="space-y-3">
        <div className="flex flex-col gap-3 md:flex-row md:items-center md:justify-between">
          <div className="relative max-w-md flex-1">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
            <input
              type="search"
              value={searchQuery}
              onChange={(e) => {
                onSearchChange(e.target.value);
                setPage(0);
              }}
              placeholder="Filter by function, file, category, or reason…"
              className="w-full rounded-xl border border-border-subtle bg-canvas/85 py-2 pl-9 pr-3 text-xs text-ink placeholder:text-ink-subtle focus:border-amber-accent/55 focus:outline-none"
            />
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            {["ALL", "Free", "Method", "Complex"].map((kind) => (
              <button
                key={kind}
                type="button"
                onClick={() => {
                  setKindFilter(kind);
                  setPage(0);
                }}
                className={cn(
                  "rounded-lg border px-2.5 py-1.5 text-[11px] font-medium transition-colors",
                  kindFilter === kind
                    ? "border-amber-accent/45 bg-amber-accent/15 text-amber-200"
                    : "border-border-subtle bg-canvas/55 text-ink-muted hover:text-ink",
                )}
              >
                {kind === "ALL" ? "All kinds" : kind}
              </button>
            ))}
          </div>
        </div>

        {topReasons.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="mr-1 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
              Backend Reason:
            </span>
            <button
              type="button"
              onClick={() => {
                setReasonFilter("ALL");
                setPage(0);
              }}
              className={cn(
                "rounded-full border px-2.5 py-1 text-[10px] font-medium transition-colors",
                reasonFilter === "ALL"
                  ? "border-border-strong bg-surface-elevated text-ink"
                  : "border-border-subtle bg-canvas/50 text-ink-muted hover:text-ink",
              )}
            >
              All ({unresolvedCalls.length.toLocaleString()})
            </button>
            {topReasons.map(([reason, count]) => (
              <button
                key={reason}
                type="button"
                onClick={() => {
                  setReasonFilter(reason);
                  setPage(0);
                }}
                className={cn(
                  "rounded-full border px-2.5 py-1 font-mono text-[10px] transition-colors",
                  reasonFilter === reason
                    ? "border-amber-accent/50 bg-amber-accent/15 text-amber-200"
                    : "border-border-subtle bg-canvas/50 text-ink-muted hover:text-ink-secondary",
                )}
              >
                {reason} ({count.toLocaleString()})
              </button>
            ))}
          </div>
        )}
      </div>

      {/* Table */}
      {slice.length === 0 ? (
        <div className="rounded-xl border border-border-subtle bg-canvas/50 py-10 text-center text-xs text-ink-muted">
          No unresolved calls match your current filters.
        </div>
      ) : (
        <div className="overflow-x-auto rounded-xl border border-border-subtle bg-canvas/55">
          <table className="w-full min-w-[780px] border-collapse text-left text-xs">
            <thead>
              <tr className="border-b border-border-subtle bg-surface/80 text-[10px] uppercase tracking-wider text-ink-subtle">
                <th className="px-4 py-2.5 font-semibold">Unresolved Target</th>
                <th className="px-4 py-2.5 font-semibold">Caller</th>
                <th className="px-4 py-2.5 font-semibold">File Location</th>
                <th className="px-4 py-2.5 font-semibold">Category</th>
                <th className="px-4 py-2.5 font-semibold">Backend Reason</th>
                <th className="px-4 py-2.5 font-semibold">Kind</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border-subtle/70">
              {slice.map(({ item: u, category }, idx) => {
                const target =
                  u.path_prefix.length > 0
                    ? `${u.path_prefix.join("::")}::${u.callee_name}`
                    : u.callee_name || "(complex)";
                return (
                  <tr
                    key={`${getSymbolIdentityKey(u.caller)}:${u.call_site.start_line}:${u.call_site.start_col}:${idx}`}
                    onClick={() =>
                      onOpenEvidence({ kind: "unresolved", item: u })
                    }
                    className="cursor-pointer transition-colors hover:bg-amber-accent/5"
                  >
                    <td className="max-w-[210px] truncate px-4 py-2.5 font-mono font-semibold text-amber-200">
                      {target}
                    </td>
                    <td
                      className="max-w-[180px] truncate px-4 py-2.5 font-mono text-ink-secondary"
                      title={u.caller.display}
                    >
                      {u.caller.fn_name}
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5 font-mono text-[11px] text-ink-muted">
                      <span className="inline-flex items-center gap-1.5">
                        <FileCode2 className="h-3 w-3 shrink-0 text-ink-subtle" />
                        <span>
                          {u.call_site.file}:{u.call_site.start_line}:
                          {u.call_site.start_col}
                        </span>
                      </span>
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5 text-[11px] text-ink-secondary">
                      {category}
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5">
                      <span className="rounded border border-amber-accent/35 bg-amber-accent/10 px-1.5 py-0.5 font-mono text-[10px] text-amber-200">
                        {u.reason}
                      </span>
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5 font-mono text-[10px] text-ink-subtle">
                      {u.call_kind}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-[11px] text-ink-subtle">
          Showing {filtered.length === 0 ? 0 : page * PAGE_SIZE + 1}–
          {Math.min((page + 1) * PAGE_SIZE, filtered.length)} of{" "}
          {filtered.length.toLocaleString()} matching unresolved calls
        </span>
        <Pagination
          page={page}
          totalItems={filtered.length}
          pageSize={PAGE_SIZE}
          onPageChange={setPage}
        />
      </div>
    </section>
  );
}