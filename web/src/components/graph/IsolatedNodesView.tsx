import {
  FileCode2,
  FlaskConical,
  GitCommitHorizontal,
  Info,
  Search,
  Terminal,
  Unlink,
} from "lucide-react";
import { useMemo, useState } from "react";
import { Pagination } from "@/components/shared/Pagination";
import type {
  IsolatedChangedEntry,
  IsolatedReason,
} from "@/lib/graph-builder";
import { cn } from "@/lib/utils";
import type { SelectedEvidence } from "@/types/evidence";

interface IsolatedNodesViewProps {
  entries: IsolatedChangedEntry[];
  searchQuery: string;
  onSearchChange: (q: string) => void;
  onOpenEvidence: (evidence: SelectedEvidence) => void;
}

const PAGE_SIZE = 25;

const REASON_META: Record<
  IsolatedReason,
  { label: string; badgeClass: string; Icon: typeof Info }
> = {
  "test-function": {
    label: "Test Function",
    badgeClass: "border-blue-accent/35 bg-blue-accent/10 text-blue-200",
    Icon: FlaskConical,
  },
  "entry-point": {
    label: "Entry Point",
    badgeClass: "border-cyan-accent/40 bg-cyan-accent/12 text-cyan-200",
    Icon: Terminal,
  },
  "callers-also-changed": {
    label: "Callers Also Changed",
    badgeClass: "border-violet-accent/40 bg-violet-accent/12 text-violet-200",
    Icon: GitCommitHorizontal,
  },
  "no-crate-roots": {
    label: "No Crate Roots",
    badgeClass: "border-amber-accent/40 bg-amber-accent/12 text-amber-200",
    Icon: Info,
  },
  "no-resolved-caller": {
    label: "No Resolved Caller",
    badgeClass: "border-slate-accent/45 bg-slate-accent/15 text-ink-secondary",
    Icon: Unlink,
  },
};

export function IsolatedNodesView({
  entries,
  searchQuery,
  onSearchChange,
  onOpenEvidence,
}: IsolatedNodesViewProps) {
  const [reasonFilter, setReasonFilter] = useState<IsolatedReason | "ALL">(
    "ALL",
  );
  const [page, setPage] = useState(0);

  const reasonCounts = useMemo(() => {
    const map = new Map<IsolatedReason, number>();
    for (const e of entries) {
      map.set(e.reason, (map.get(e.reason) ?? 0) + 1);
    }
    return Array.from(map.entries()).sort((a, b) => b[1] - a[1]);
  }, [entries]);

  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return entries.filter((e) => {
      if (reasonFilter !== "ALL" && e.reason !== reasonFilter) return false;
      if (!q) return true;
      return (
        e.matched.matched_symbol.display.toLowerCase().includes(q) ||
        e.matched.file.toLowerCase().includes(q) ||
        e.explanation.toLowerCase().includes(q)
      );
    });
  }, [entries, reasonFilter, searchQuery]);

  const slice = filtered.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE);

  return (
    <section
      aria-label="Isolated changed functions"
      className="surface-card space-y-4 rounded-2xl p-5"
    >
      <div className="flex items-start gap-3 rounded-xl border border-cyan-accent/30 bg-cyan-accent/8 px-4 py-3 text-xs leading-relaxed text-cyan-100">
        <Info className="mt-0.5 h-4 w-4 shrink-0 text-cyan-accent" />
        <div>
          <p className="font-semibold">
            {entries.length.toLocaleString()} isolated changed{" "}
            {entries.length === 1 ? "function" : "functions"} — still tracked
            and analyzed
          </p>
          <p className="mt-0.5 opacity-90">
            These functions were matched in the target commit snapshot but have
            no confirmed unchanged incoming caller path. Isolated does{" "}
            <strong>not</strong> mean unchanged or safe — review the exact
            reason for each item below.
          </p>
        </div>
      </div>

      {/* Search & reason filter pills */}
      <div className="space-y-3">
        <div className="relative max-w-md">
          <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
          <input
            type="search"
            value={searchQuery}
            onChange={(e) => {
              onSearchChange(e.target.value);
              setPage(0);
            }}
            placeholder="Search isolated changed functions or files…"
            className="w-full rounded-xl border border-border-subtle bg-canvas/85 py-2 pl-9 pr-3 text-xs text-ink placeholder:text-ink-subtle focus:border-cyan-accent/55 focus:outline-none"
          />
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={() => {
              setReasonFilter("ALL");
              setPage(0);
            }}
            className={cn(
              "rounded-full border px-2.5 py-1 text-[10px] font-medium transition-colors",
              reasonFilter === "ALL"
                ? "border-cyan-accent/50 bg-cyan-accent/15 text-cyan-100"
                : "border-border-subtle bg-canvas/50 text-ink-muted hover:text-ink",
            )}
          >
            All ({entries.length.toLocaleString()})
          </button>
          {reasonCounts.map(([reason, count]) => {
            const meta = REASON_META[reason];
            return (
              <button
                key={reason}
                type="button"
                onClick={() => {
                  setReasonFilter(reason);
                  setPage(0);
                }}
                className={cn(
                  "rounded-full border px-2.5 py-1 text-[10px] font-medium transition-colors",
                  reasonFilter === reason
                    ? meta.badgeClass
                    : "border-border-subtle bg-canvas/50 text-ink-muted hover:text-ink-secondary",
                )}
              >
                {meta.label} ({count.toLocaleString()})
              </button>
            );
          })}
        </div>
      </div>

      {/* Table */}
      {slice.length === 0 ? (
        <div className="rounded-xl border border-border-subtle bg-canvas/50 py-10 text-center text-xs text-ink-muted">
          {entries.length === 0
            ? "No isolated changed functions exist in this analysis."
            : "No isolated functions match your current filter."}
        </div>
      ) : (
        <div className="overflow-x-auto rounded-xl border border-border-subtle bg-canvas/55">
          <table className="w-full min-w-[700px] border-collapse text-left text-xs">
            <thead>
              <tr className="border-b border-border-subtle bg-surface/80 text-[10px] uppercase tracking-wider text-ink-subtle">
                <th className="px-4 py-2.5 font-semibold">Changed Function</th>
                <th className="px-4 py-2.5 font-semibold">File Location</th>
                <th className="px-4 py-2.5 font-semibold">Status Reason</th>
                <th className="px-4 py-2.5 font-semibold">Explanation</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border-subtle/70">
              {slice.map((entry) => {
                const meta = REASON_META[entry.reason];
                const Icon = meta.Icon;
                return (
                  <tr
                    key={entry.id}
                    onClick={() =>
                      onOpenEvidence({ kind: "matched", item: entry.matched })
                    }
                    className="cursor-pointer transition-colors hover:bg-cyan-accent/5"
                  >
                    <td
                      className="max-w-[240px] truncate px-4 py-2.5 font-mono font-semibold text-cyan-200"
                      title={entry.matched.matched_symbol.display}
                    >
                      {entry.matched.matched_symbol.fn_name}
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5 font-mono text-[11px] text-ink-muted">
                      <span className="inline-flex items-center gap-1.5">
                        <FileCode2 className="h-3 w-3 shrink-0 text-ink-subtle" />
                        <span>
                          {entry.matched.file}:{entry.matched.start_line}–
                          {entry.matched.end_line}
                        </span>
                      </span>
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5">
                      <span
                        className={cn(
                          "inline-flex items-center gap-1 rounded border px-1.5 py-0.5 text-[10px] font-medium",
                          meta.badgeClass,
                        )}
                      >
                        <Icon className="h-3 w-3 shrink-0" />
                        <span>{meta.label}</span>
                      </span>
                    </td>
                    <td className="px-4 py-2.5 text-[11px] leading-relaxed text-ink-muted">
                      {entry.explanation}
                      {entry.outgoingUnresolvedCount > 0 && (
                        <span className="ml-1.5 font-mono text-[10px] text-amber-200/90">
                          ({entry.outgoingUnresolvedCount} outgoing unresolved)
                        </span>
                      )}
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
          {filtered.length.toLocaleString()} isolated functions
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