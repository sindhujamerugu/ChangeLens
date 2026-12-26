import { ArrowRight, Info, Search } from "lucide-react";
import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { EvidenceDrawerContent } from "@/components/evidence/EvidenceDrawer";
import { Pagination } from "@/components/shared/Pagination";
import { useWorkspace } from "@/context/WorkspaceContext";
import { cn, getSymbolIdentityKey } from "@/lib/utils";
import type { SelectedEvidence } from "@/types/evidence";

type EvidenceCategory = "all" | "matched" | "impacted" | "unresolved" | "skipped";

interface EvidenceListEntry {
  key: string;
  label: string;
  subtitle: string;
  badge: string;
  badgeTone: string;
  evidence: SelectedEvidence;
}

const PAGE_SIZE = 40;

export function EvidencePage() {
  const { activeResult } = useWorkspace();
  const [category, setCategory] = useState<EvidenceCategory>("all");
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);

  const entries = useMemo<EvidenceListEntry[]>(() => {
    if (!activeResult) return [];
    const list: EvidenceListEntry[] = [];

    for (const m of activeResult.matched_changed_functions) {
      const key = `matched:${m.file}:${m.fn_name}:${m.start_line}:${m.end_line}`;
      list.push({
        key,
        label: m.matched_symbol?.display ?? `${m.file}::${m.fn_name}`,
        subtitle: `${m.file}:${m.start_line}-${m.end_line}`,
        badge: m.match_status,
        badgeTone:
          m.match_status === "Confirmed"
            ? "border-emerald-accent/35 bg-emerald-accent/10 text-emerald-700"
            : "border-amber-accent/35 bg-amber-accent/10 text-amber-800",
        evidence: { kind: "matched", item: m },
      });
    }

    for (const imp of activeResult.directly_impacted) {
      list.push({
        key: `direct:${getSymbolIdentityKey(imp.symbol)}`,
        label: imp.symbol.display,
        subtitle: `${imp.symbol.file}:${imp.start_line}-${imp.end_line}`,
        badge: "Direct (1)",
        badgeTone: "border-cyan-accent/35 bg-cyan-accent/10 text-sky-800",
        evidence: { kind: "impacted", item: imp, relationship: "direct" },
      });
    }

    for (const imp of activeResult.indirectly_impacted) {
      list.push({
        key: `indirect:${getSymbolIdentityKey(imp.symbol)}`,
        label: imp.symbol.display,
        subtitle: `${imp.symbol.file}:${imp.start_line}-${imp.end_line}`,
        badge: `Indirect (${imp.hop_distance})`,
        badgeTone: "border-blue-accent/35 bg-blue-accent/10 text-blue-800",
        evidence: { kind: "impacted", item: imp, relationship: "indirect" },
      });
    }

    activeResult.unresolved_calls.forEach((u, idx) => {
      const target =
        u.path_prefix.length > 0
          ? `${u.path_prefix.join("::")}::${u.callee_name}`
          : u.callee_name || "(complex)";
      list.push({
        key: `unresolved:${getSymbolIdentityKey(u.caller)}:${u.call_site.start_line}:${u.call_site.start_col}:${idx}`,
        label: `${u.caller.fn_name} → ${target}`,
        subtitle: `${u.call_site.file}:${u.call_site.start_line}:${u.call_site.start_col}`,
        badge: u.reason,
        badgeTone: "border-amber-accent/35 bg-amber-accent/10 text-amber-800",
        evidence: { kind: "unresolved", item: u },
      });
    });

    activeResult.skipped_changes.forEach((s, idx) => {
      list.push({
        key: `skipped:${s.file}:${s.fn_name}:${s.side}:${idx}`,
        label: `${s.file}::${s.fn_name}`,
        subtitle: `${s.side} side`,
        badge: s.reason,
        badgeTone: "border-slate-accent/35 bg-slate-accent/15 text-ink-muted",
        evidence: { kind: "skipped", item: s },
      });
    });

    return list;
  }, [activeResult]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return entries.filter((e) => {
      if (category !== "all" && e.evidence.kind !== category) {
        return false;
      }
      if (!q) return true;
      return (
        e.label.toLowerCase().includes(q) ||
        e.subtitle.toLowerCase().includes(q) ||
        e.badge.toLowerCase().includes(q)
      );
    });
  }, [category, entries, query]);

  if (!activeResult) {
    return (
      <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
        <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-emerald-200 bg-gradient-to-br from-emerald-50 to-teal-50 text-emerald-700">
          <Info className="h-6 w-6" />
        </div>
        <div className="max-w-xl space-y-1.5">
          <h2 className="text-xl font-bold text-ink">
            Code Evidence Explorer
          </h2>
          <p className="text-sm leading-relaxed text-ink-muted">
            Run an analysis first to browse exact symbol identities, call-site
            coordinates, hop chains, and unresolved/skipped evidence.
          </p>
        </div>
        <Link
          to="/workspace"
          className="cta-gradient inline-flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-semibold text-white"
        >
          Open Workspace
          <ArrowRight className="h-4 w-4" />
        </Link>
      </div>
    );
  }

  const pageSlice = filtered.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE);
  const activeEntry =
    filtered.find((e) => e.key === selectedKey) ?? pageSlice[0] ?? null;

  return (
    <div className="space-y-5">
      <div className="hero-brand-card rounded-2xl p-6">
        <div className="relative z-10 flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <span className="inline-flex items-center gap-1.5 rounded-full border border-white/20 bg-white/10 px-2.5 py-0.5 text-[10.5px] font-semibold uppercase tracking-wider text-white/90">
              Source Evidence
            </span>
            <h2 className="pt-1 text-xl font-bold tracking-tight text-white sm:text-2xl">
              Code Evidence Explorer
            </h2>
            <p className="text-sm text-indigo-100/90">
              Select any item to inspect its full SymbolId identity, exact
              file:line:col span, caller-to-callee path, and candidate symbols.
            </p>
          </div>
          <span className="rounded-xl border border-white/20 bg-white/10 px-3 py-1.5 font-mono text-xs font-semibold text-white">
            {filtered.length.toLocaleString()} item(s)
          </span>
        </div>
      </div>

      <div className="grid gap-5 lg:grid-cols-12">
        {/* Left list */}
        <section className="surface-card flex flex-col gap-3 rounded-2xl p-4 lg:col-span-5">
          <div className="relative">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
            <input
              type="search"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setPage(0);
              }}
              placeholder="Filter evidence…"
              className="w-full rounded-xl border border-border-subtle bg-canvas/85 py-2 pl-9 pr-3 text-xs text-ink placeholder:text-ink-subtle focus:border-cyan-accent/50 focus:outline-none"
            />
          </div>

          <div className="flex flex-wrap gap-1.5">
            {(
              [
                ["all", "All"],
                ["matched", "Matched"],
                ["impacted", "Impacted"],
                ["unresolved", "Unresolved"],
                ["skipped", "Skipped"],
              ] as [EvidenceCategory, string][]
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                onClick={() => {
                  setCategory(id);
                  setPage(0);
                }}
                className={cn(
                  "rounded-lg border px-2.5 py-1 text-[11px] font-semibold transition-all",
                  category === id
                    ? "border-indigo-500 bg-gradient-to-r from-indigo-700 to-violet-600 text-white shadow-xs"
                    : "border-border-subtle bg-white text-ink-muted hover:border-indigo-200 hover:text-indigo-900",
                )}
              >
                {label}
              </button>
            ))}
          </div>

          {pageSlice.length === 0 ? (
            <p className="py-6 text-center text-xs text-ink-muted">
              No evidence items match your filter.
            </p>
          ) : (
            <ul className="max-h-[560px] space-y-1.5 overflow-y-auto pr-1">
              {pageSlice.map((entry) => {
                const selected = activeEntry?.key === entry.key;
                return (
                  <li key={entry.key}>
                    <button
                      type="button"
                      onClick={() => setSelectedKey(entry.key)}
                      className={cn(
                        "w-full rounded-xl border p-3 text-left transition-all",
                        selected
                          ? "border-indigo-400 bg-gradient-to-r from-indigo-50 to-violet-50/70 shadow-xs"
                          : "border-border-subtle bg-white hover:border-indigo-200 hover:bg-indigo-50/30",
                      )}
                    >
                      <div className="flex items-start justify-between gap-2">
                        <span className="truncate font-mono text-xs font-medium text-ink">
                          {entry.label}
                        </span>
                        <span
                          className={cn(
                            "shrink-0 rounded border px-1.5 py-0.5 font-mono text-[10px]",
                            entry.badgeTone,
                          )}
                        >
                          {entry.badge}
                        </span>
                      </div>
                      <div className="mt-1 truncate font-mono text-[10px] text-ink-subtle">
                        {entry.subtitle}
                      </div>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}

          <Pagination
            page={page}
            totalItems={filtered.length}
            pageSize={PAGE_SIZE}
            onPageChange={setPage}
          />
        </section>

        {/* Right inspector */}
        <section className="surface-card rounded-2xl p-5 lg:col-span-7">
          {activeEntry ? (
            <div className="space-y-4">
              <EvidenceDrawerContent evidence={activeEntry.evidence} />
              <div className="flex items-start gap-2 rounded-xl border border-border-subtle bg-canvas/55 p-3 text-[11px] text-ink-subtle">
                <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span>
                  Raw source code snippets are not returned by the current
                  backend API. Coordinates point to committed Git tree
                  positions.
                </span>
              </div>
            </div>
          ) : (
            <p className="text-sm text-ink-muted">
              Select an item on the left to inspect its evidence.
            </p>
          )}
        </section>
      </div>
    </div>
  );
}
