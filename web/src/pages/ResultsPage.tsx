import {
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  ChevronRight,
  FileCode2,
  Info,
  Search,
  ShieldAlert,
} from "lucide-react";
import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import {
  CallSiteCoord,
  EvidenceCoord,
} from "@/components/evidence/EvidenceCoord";
import { AnalysisCoverageBanner } from "@/components/shared/AnalysisCoverageBanner";
import { Pagination } from "@/components/shared/Pagination";
import { useWorkspace } from "@/context/WorkspaceContext";
import {
  dedupeCaveats,
  formatCompleteness,
  formatNullableCount,
  formatRiskScore,
  formatUnsupportedExtensions,
  riskLevelTone,
} from "@/lib/format";
import { cn, getSymbolIdentityKey } from "@/lib/utils";
import type {
  ChangedFileDto,
  ChangedFunctionDto,
  ImpactedFunctionDto,
} from "@/types/api";

type ResultsTab =
  | "changed"
  | "matched"
  | "direct"
  | "indirect"
  | "unresolved"
  | "skipped"
  | "diagnostics";

const PAGE_SIZE = 50;

function fileStatusTone(status: ChangedFileDto["status"]): string {
  switch (status) {
    case "Added":
      return "border-emerald-accent/35 bg-emerald-accent/10 text-emerald-700";
    case "Modified":
      return "border-violet-accent/35 bg-violet-accent/10 text-indigo-800";
    case "Deleted":
      return "border-rose-accent/35 bg-rose-accent/10 text-red-800";
    case "Renamed":
      return "border-cyan-accent/35 bg-cyan-accent/10 text-sky-800";
  }
}

function changeKindTone(kind: ChangedFunctionDto["change_kind"]): string {
  switch (kind) {
    case "Added":
      return "border-emerald-accent/35 bg-emerald-accent/10 text-emerald-700";
    case "Modified":
      return "border-violet-accent/35 bg-violet-accent/10 text-indigo-800";
    case "Deleted":
      return "border-rose-accent/35 bg-rose-accent/10 text-red-800";
  }
}

function matchTone(status: string): string {
  switch (status) {
    case "Confirmed":
      return "border-emerald-accent/35 bg-emerald-accent/10 text-emerald-700";
    case "Probable":
      return "border-cyan-accent/35 bg-cyan-accent/10 text-sky-800";
    case "Ambiguous":
      return "border-amber-accent/35 bg-amber-accent/10 text-amber-800";
    default:
      return "border-slate-accent/35 bg-slate-accent/15 text-ink-muted";
  }
}

export function ResultsPage() {
  const { activeResult, openEvidence } = useWorkspace();
  const [activeTab, setActiveTab] = useState<ResultsTab>("changed");
  const [query, setQuery] = useState("");
  const [changeKindFilter, setChangeKindFilter] = useState<string>("All");
  const [unresolvedReasonFilter, setUnresolvedReasonFilter] =
    useState<string>("All");
  const [unresolvedKindFilter, setUnresolvedKindFilter] =
    useState<string>("All");
  const [skippedReasonFilter, setSkippedReasonFilter] = useState<string>("All");
  const [skippedSideFilter, setSkippedSideFilter] = useState<string>("All");
  const [page, setPage] = useState(0);

  const switchTab = (tab: ResultsTab) => {
    setActiveTab(tab);
    setPage(0);
  };

  const normalizedQuery = query.trim().toLowerCase();

  const unresolvedReasons = useMemo(() => {
    if (!activeResult) return [];
    return Array.from(
      new Set(activeResult.unresolved_calls.map((u) => u.reason)),
    ).sort();
  }, [activeResult]);

  const skippedReasons = useMemo(() => {
    if (!activeResult) return [];
    return Array.from(
      new Set(activeResult.skipped_changes.map((s) => s.reason)),
    ).sort();
  }, [activeResult]);

  const filteredFiles = useMemo(() => {
    if (!activeResult) return [];
    if (!normalizedQuery) return activeResult.changed_files;
    return activeResult.changed_files.filter(
      (f) =>
        f.old_path.toLowerCase().includes(normalizedQuery) ||
        f.new_path.toLowerCase().includes(normalizedQuery) ||
        f.status.toLowerCase().includes(normalizedQuery),
    );
  }, [activeResult, normalizedQuery]);

  const filteredFunctions = useMemo(() => {
    if (!activeResult) return [];
    return activeResult.changed_functions.filter((fn) => {
      if (changeKindFilter !== "All" && fn.change_kind !== changeKindFilter) {
        return false;
      }
      if (!normalizedQuery) return true;
      return (
        fn.name.toLowerCase().includes(normalizedQuery) ||
        fn.file.toLowerCase().includes(normalizedQuery) ||
        fn.change_kind.toLowerCase().includes(normalizedQuery)
      );
    });
  }, [activeResult, changeKindFilter, normalizedQuery]);

  const filteredMatched = useMemo(() => {
    if (!activeResult) return [];
    if (!normalizedQuery) return activeResult.matched_changed_functions;
    return activeResult.matched_changed_functions.filter(
      (m) =>
        m.fn_name.toLowerCase().includes(normalizedQuery) ||
        m.file.toLowerCase().includes(normalizedQuery) ||
        m.match_status.toLowerCase().includes(normalizedQuery) ||
        (m.matched_symbol?.display.toLowerCase().includes(normalizedQuery) ??
          false),
    );
  }, [activeResult, normalizedQuery]);

  const filteredDirect = useMemo(() => {
    if (!activeResult) return [];
    if (!normalizedQuery) return activeResult.directly_impacted;
    return activeResult.directly_impacted.filter(
      (i) =>
        i.symbol.display.toLowerCase().includes(normalizedQuery) ||
        i.symbol.file.toLowerCase().includes(normalizedQuery) ||
        i.symbol.fn_name.toLowerCase().includes(normalizedQuery),
    );
  }, [activeResult, normalizedQuery]);

  const filteredIndirect = useMemo(() => {
    if (!activeResult) return [];
    if (!normalizedQuery) return activeResult.indirectly_impacted;
    return activeResult.indirectly_impacted.filter(
      (i) =>
        i.symbol.display.toLowerCase().includes(normalizedQuery) ||
        i.symbol.file.toLowerCase().includes(normalizedQuery) ||
        i.symbol.fn_name.toLowerCase().includes(normalizedQuery),
    );
  }, [activeResult, normalizedQuery]);

  const filteredUnresolved = useMemo(() => {
    if (!activeResult) return [];
    return activeResult.unresolved_calls.filter((u) => {
      if (
        unresolvedReasonFilter !== "All" &&
        u.reason !== unresolvedReasonFilter
      ) {
        return false;
      }
      if (
        unresolvedKindFilter !== "All" &&
        u.call_kind !== unresolvedKindFilter
      ) {
        return false;
      }
      if (!normalizedQuery) return true;
      const target =
        u.path_prefix.length > 0
          ? `${u.path_prefix.join("::")}::${u.callee_name}`
          : u.callee_name;
      return (
        u.caller.display.toLowerCase().includes(normalizedQuery) ||
        target.toLowerCase().includes(normalizedQuery) ||
        u.reason.toLowerCase().includes(normalizedQuery) ||
        u.call_site.file.toLowerCase().includes(normalizedQuery)
      );
    });
  }, [
    activeResult,
    normalizedQuery,
    unresolvedKindFilter,
    unresolvedReasonFilter,
  ]);

  const filteredSkipped = useMemo(() => {
    if (!activeResult) return [];
    return activeResult.skipped_changes.filter((s) => {
      if (skippedReasonFilter !== "All" && s.reason !== skippedReasonFilter) {
        return false;
      }
      if (skippedSideFilter !== "All" && s.side !== skippedSideFilter) {
        return false;
      }
      if (!normalizedQuery) return true;
      return (
        s.fn_name.toLowerCase().includes(normalizedQuery) ||
        s.file.toLowerCase().includes(normalizedQuery) ||
        s.reason.toLowerCase().includes(normalizedQuery)
      );
    });
  }, [activeResult, normalizedQuery, skippedReasonFilter, skippedSideFilter]);

  const filteredDiagnostics = useMemo(() => {
    if (!activeResult) return [];
    if (!normalizedQuery) return activeResult.module_diagnostics;
    return activeResult.module_diagnostics.filter(
      (d) =>
        d.declaring_file.toLowerCase().includes(normalizedQuery) ||
        d.declared_name.toLowerCase().includes(normalizedQuery) ||
        d.status.toLowerCase().includes(normalizedQuery),
    );
  }, [activeResult, normalizedQuery]);

  if (!activeResult) {
    return (
      <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
        <Info className="h-7 w-7 text-cyan-accent" />
        <div className="max-w-xl space-y-1.5">
          <h2 className="text-xl font-semibold text-ink">
            No Analysis Results Loaded
          </h2>
          <p className="text-sm leading-relaxed text-ink-muted">
            Run a real comparison from the Workspace or reload a cached snapshot
            from History. ChangeLens never displays placeholder metrics.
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

  const { metadata, graph_stats, risk_assessment } = activeResult;
  const caveats = dedupeCaveats(
    activeResult.caveats,
    risk_assessment?.caveats,
  );
  const unresolvedCount = graph_stats?.unresolved_call_count ?? 0;
  const zeroResolvedImpacts =
    graph_stats !== null &&
    activeResult.directly_impacted.length === 0 &&
    activeResult.indirectly_impacted.length === 0;

  const tabs: { id: ResultsTab; label: string; count: string; tone?: string }[] =
    [
      {
        id: "changed",
        label: "Changed",
        count: String(activeResult.changed_functions.length),
      },
      {
        id: "matched",
        label: "Matched",
        count: formatNullableCount(
          graph_stats ? activeResult.matched_changed_functions.length : null,
        ),
      },
      {
        id: "direct",
        label: "Direct Impacts",
        count: formatNullableCount(
          graph_stats ? activeResult.directly_impacted.length : null,
        ),
        tone: "text-sky-700",
      },
      {
        id: "indirect",
        label: "Indirect Impacts",
        count: formatNullableCount(
          graph_stats ? activeResult.indirectly_impacted.length : null,
        ),
        tone: "text-blue-700",
      },
      {
        id: "unresolved",
        label: "Unresolved Calls",
        count: formatNullableCount(
          graph_stats ? graph_stats.unresolved_call_count : null,
        ),
        tone: unresolvedCount > 0 ? "text-amber-700" : undefined,
      },
      {
        id: "skipped",
        label: "Skipped",
        count: formatNullableCount(
          graph_stats ? graph_stats.skipped_change_count : null,
        ),
      },
      {
        id: "diagnostics",
        label: "Diagnostics",
        count: formatNullableCount(
          graph_stats ? activeResult.module_diagnostics.length : null,
        ),
      },
    ];

  const renderImpactedList = (
    items: ImpactedFunctionDto[],
    relationship: "direct" | "indirect",
  ) => {
    if (!graph_stats) {
      return (
        <p className="text-sm text-ink-muted">
          Graph analysis was skipped (<code className="font-mono">include_graph = false</code>).
        </p>
      );
    }
    if (items.length === 0) {
      return (
        <div className="space-y-2 rounded-xl border border-border-subtle bg-canvas/50 p-5 text-sm text-ink-muted">
          <p className="font-medium text-ink">
            No {relationship} impacted functions matched this view.
          </p>
          {unresolvedCount > 0 && (
            <p className="text-xs text-amber-800/90">
              Reminder: {unresolvedCount.toLocaleString()} unresolved call(s)
              were not traversed. Zero resolved {relationship} impacts does not
              prove no callers are affected.
            </p>
          )}
        </div>
      );
    }

    const slice = items.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE);
    return (
      <div className="space-y-3">
        <div className="overflow-x-auto rounded-xl border border-border-subtle">
          <table className="w-full min-w-[680px] text-left text-xs">
            <thead className="border-b border-border-subtle bg-canvas/80 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
              <tr>
                <th className="px-4 py-3">Function</th>
                <th className="px-4 py-3">Location</th>
                <th className="px-4 py-3">Hops</th>
                <th className="px-4 py-3">First Call Site</th>
                <th className="px-4 py-3 text-right">Evidence</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border-subtle/70">
              {slice.map((imp) => {
                const firstStep = imp.path_to_changed[0];
                return (
                  <tr
                    key={getSymbolIdentityKey(imp.symbol)}
                    onClick={() =>
                      openEvidence({ kind: "impacted", item: imp, relationship })
                    }
                    className="cursor-pointer bg-surface/50 transition-colors hover:bg-surface-elevated/80"
                  >
                    <td className="px-4 py-3 font-mono font-medium text-ink">
                      {imp.symbol.display}
                    </td>
                    <td className="px-4 py-3">
                      <EvidenceCoord
                        file={imp.symbol.file}
                        startLine={imp.start_line}
                        endLine={imp.end_line}
                      />
                    </td>
                    <td className="px-4 py-3">
                      <span
                        className={cn(
                          "rounded border px-1.5 py-0.5 font-mono text-[11px]",
                          relationship === "direct"
                            ? "border-cyan-accent/35 bg-cyan-accent/10 text-sky-800"
                            : "border-blue-accent/35 bg-blue-accent/10 text-blue-800",
                        )}
                      >
                        {imp.hop_distance}
                      </span>
                    </td>
                    <td className="px-4 py-3">
                      {firstStep ? (
                        <CallSiteCoord callSite={firstStep.call_site} />
                      ) : (
                        <span className="text-ink-subtle">N/A</span>
                      )}
                    </td>
                    <td className="px-4 py-3 text-right">
                      <span className="inline-flex items-center gap-1 text-sky-700">
                        Inspect
                        <ChevronRight className="h-3.5 w-3.5" />
                      </span>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
        <Pagination
          page={page}
          totalItems={items.length}
          pageSize={PAGE_SIZE}
          onPageChange={setPage}
        />
      </div>
    );
  };

  return (
    <div className="space-y-6">
      {/* Header */}
      <section className="hero-brand-card rounded-2xl p-6">
        <div className="relative z-10 flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
          <div className="min-w-0 space-y-1.5">
            <div className="flex flex-wrap items-center gap-2">
              <span className="rounded-full border border-white/20 bg-white/10 px-2.5 py-0.5 text-[11px] font-semibold text-white">
                API v{metadata.version}
              </span>
              <span className="rounded-full border border-cyan-300/35 bg-cyan-400/15 px-2.5 py-0.5 font-mono text-[11px] font-medium text-cyan-100">
                {metadata.base_ref} → {metadata.target_ref}
              </span>
              {metadata.snapshot_ref && (
                <span className="font-mono text-[11px] text-indigo-100/80">
                  snapshot: {metadata.snapshot_ref}
                </span>
              )}
            </div>
            <h2 className="truncate font-mono text-base font-bold text-white sm:text-xl">
              {metadata.repo_path}
            </h2>
            {graph_stats && (
              <p className="font-mono text-[11px] text-indigo-100/85">
                {graph_stats.crate_root_count} crate root(s) ·{" "}
                {graph_stats.node_count} node(s) · {graph_stats.edge_count}{" "}
                resolved edge(s)
              </p>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Link
              to="/risk"
              className="inline-flex items-center gap-1.5 rounded-xl bg-white px-3.5 py-2 text-xs font-semibold text-indigo-900 shadow-sm transition-transform hover:-translate-y-0.5"
            >
              <ShieldAlert className="h-3.5 w-3.5 text-orange-600" />
              Risk Report
            </Link>
            <Link
              to="/evidence"
              className="inline-flex items-center gap-1.5 rounded-xl border border-white/25 bg-white/12 px-3.5 py-2 text-xs font-semibold text-white backdrop-blur-xs transition-colors hover:bg-white/20"
            >
              <FileCode2 className="h-3.5 w-3.5" />
              Evidence Explorer
            </Link>
            <Link
              to="/workspace"
              className="rounded-xl border border-white/25 bg-white/10 px-3.5 py-2 text-xs font-semibold text-white/90 transition-colors hover:bg-white/20"
            >
              New Comparison
            </Link>
          </div>
        </div>
      </section>

      {/* Analysis coverage & unsupported files */}
      <AnalysisCoverageBanner coverage={activeResult.analysis_coverage} />

      {/* KPI strip */}
      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
        <div className="surface-card card-interactive rounded-2xl border-l-4 border-l-indigo-500 p-5">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-indigo-800/80">
            Changed Files / Functions
          </div>
          <div className="mt-2 font-mono text-2xl font-bold text-ink">
            {activeResult.analysis_coverage
              ? activeResult.analysis_coverage.total_changed_files
              : activeResult.changed_files.length}{" "}
            <span className="text-sm font-normal text-ink-muted">
              / {metadata.total_changed_functions} fn
            </span>
          </div>
          <div className="mt-1 text-xs text-ink-subtle">
            {activeResult.analysis_coverage?.analysis_status ===
            "NoSupportedFiles"
              ? `0 analyzed · ${activeResult.analysis_coverage.unsupported_file_count} unsupported (${formatUnsupportedExtensions(activeResult.analysis_coverage)})`
              : activeResult.analysis_coverage &&
                  activeResult.analysis_coverage.unsupported_file_count > 0
                ? `${activeResult.analysis_coverage.analyzed_file_count} analyzed · ${activeResult.analysis_coverage.unsupported_file_count} unsupported`
                : metadata.any_changed_files
                  ? `${metadata.files_with_function_hits} file(s) with function hits`
                  : "No changed files between refs"}
          </div>
        </div>

        <div className="surface-card card-interactive rounded-2xl border-l-4 border-l-teal-500 p-5">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-teal-800/80">
            Resolved Impacts
          </div>
          <div className="mt-2 font-mono text-2xl font-bold text-teal-700">
            {formatNullableCount(
              graph_stats ? activeResult.directly_impacted.length : null,
            )}{" "}
            <span className="text-sm font-normal text-ink-muted">direct</span>
          </div>
          <div className="mt-1 font-mono text-xs text-cyan-800">
            {formatNullableCount(
              graph_stats ? activeResult.indirectly_impacted.length : null,
            )}{" "}
            indirect
          </div>
        </div>

        <div className="surface-card card-interactive rounded-2xl border-l-4 border-l-amber-500 p-5">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-amber-800/80">
            Unresolved / Skipped
          </div>
          <div className="mt-2 font-mono text-2xl font-bold text-amber-700">
            {formatNullableCount(
              graph_stats ? graph_stats.unresolved_call_count : null,
            )}{" "}
            <span className="text-sm font-normal text-ink-muted">
              /{" "}
              {formatNullableCount(
                graph_stats ? graph_stats.skipped_change_count : null,
              )}
            </span>
          </div>
          <div className="mt-1 text-xs text-ink-subtle">
            {graph_stats
              ? `${activeResult.matched_changed_functions.length} matched target(s)`
              : "Graph analysis skipped"}
          </div>
        </div>

        <div className="surface-card card-interactive rounded-2xl border-l-4 border-l-violet-500 p-5">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-violet-800/80">
            Risk Assessment
          </div>
          {risk_assessment ? (
            <>
              <div className="mt-2 flex items-center gap-2">
                <span className="font-mono text-2xl font-bold text-ink">
                  {risk_assessment.score === null
                    ? "N/A"
                    : formatRiskScore(risk_assessment.score)}
                </span>
                <span
                  className={cn(
                    "rounded-md border px-2 py-0.5 text-xs font-medium",
                    riskLevelTone(risk_assessment.level),
                  )}
                >
                  {risk_assessment.level}
                </span>
              </div>
              <div className="mt-1 text-xs text-ink-subtle">
                Completeness:{" "}
                <span className="font-mono text-ink-secondary">
                  {formatCompleteness(risk_assessment.data_completeness_pct)}
                </span>
                {activeResult.analysis_coverage?.analysis_status ===
                  "NoSupportedFiles" && (
                  <span className="block pt-0.5 text-[11px] text-red-700">
                    No supported source code available for analysis
                  </span>
                )}
              </div>
            </>
          ) : (
            <>
              <div className="mt-2 font-mono text-2xl font-bold text-ink-subtle">
                N/A
              </div>
              <div className="mt-1 text-xs text-ink-subtle">
                Risk assessment skipped
              </div>
            </>
          )}
        </div>
      </div>

      {/* Prominent unresolved-calls warning banner (critical honesty guard) */}
      {unresolvedCount > 0 && (
        <section
          role="alert"
          className="rounded-2xl border border-amber-accent/45 bg-amber-accent/10 p-5 text-amber-900"
        >
          <div className="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
            <div className="flex items-start gap-3">
              <AlertTriangle className="mt-0.5 h-5 w-5 shrink-0 text-amber-accent" />
              <div className="space-y-1 text-xs leading-relaxed">
                <h3 className="text-sm font-semibold text-amber-900">
                  {unresolvedCount.toLocaleString()} unresolved call(s) were not
                  traversed
                </h3>
                <p className="text-amber-900/90">
                  {zeroResolvedImpacts ? (
                    <>
                      <strong>
                        Zero resolved impacts is NOT proof that no code is
                        affected.
                      </strong>{" "}
                      Static conservative analysis leaves dynamic dispatch,
                      external imports, unknown receivers, and unsupported
                      syntax unresolved.
                    </>
                  ) : (
                    <>
                      Additional callers reachable through unresolved calls are
                      not included in the resolved direct/indirect impact counts
                      above.
                    </>
                  )}
                </p>
                <p className="text-amber-900/80">
                  The risk score is a review-priority heuristic, not a guarantee
                  of safety or absence of runtime bugs.
                </p>
              </div>
            </div>
            <button
              type="button"
              onClick={() => switchTab("unresolved")}
              className="shrink-0 rounded-xl border border-amber-300 bg-white/85 px-3.5 py-2 text-xs font-semibold text-amber-900 shadow-xs transition-colors hover:bg-white"
            >
              Inspect Unresolved Calls
            </button>
          </div>
        </section>
      )}

      {/* Main tabbed report */}
      <section className="surface-card rounded-2xl p-5 sm:p-6 space-y-5">
        {/* Tabs */}
        <div
          className="flex flex-wrap gap-2 border-b border-border-subtle pb-4"
          role="tablist"
          aria-label="Analysis report sections"
        >
          {tabs.map((tab) => {
            const active = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => switchTab(tab.id)}
                className={cn(
                  "inline-flex items-center gap-2 rounded-xl border px-3 py-1.5 text-xs font-semibold transition-all",
                  active
                    ? "border-indigo-600 bg-gradient-to-r from-indigo-700 to-violet-600 text-white shadow-xs"
                    : "border-border-subtle bg-white text-ink-muted hover:border-indigo-200 hover:text-indigo-900",
                )}
              >
                <span>{tab.label}</span>
                <span
                  className={cn(
                    "rounded px-1.5 py-0.5 font-mono text-[10px]",
                    active
                      ? "bg-white/20 text-white"
                      : cn("bg-canvas", tab.tone ?? "text-ink-subtle"),
                  )}
                >
                  {tab.count}
                </span>
              </button>
            );
          })}
        </div>

        {/* Search & contextual filters */}
        <div className="flex flex-col gap-3 md:flex-row md:items-center md:justify-between">
          <div className="relative flex-1 max-w-md">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
            <input
              type="search"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setPage(0);
              }}
              placeholder="Search files, symbols, reasons…"
              className="w-full rounded-xl border border-border-subtle bg-canvas/85 py-2 pl-9 pr-3 text-xs text-ink placeholder:text-ink-subtle focus:border-cyan-accent/50 focus:outline-none focus:ring-2 focus:ring-cyan-accent/20"
            />
          </div>

          {activeTab === "changed" && (
            <div className="flex flex-wrap gap-1.5">
              {["All", "Added", "Modified", "Deleted"].map((kind) => (
                <button
                  key={kind}
                  type="button"
                  onClick={() => setChangeKindFilter(kind)}
                  className={cn(
                    "rounded-lg border px-2.5 py-1 text-[11px] font-medium transition-colors",
                    changeKindFilter === kind
                      ? "border-violet-accent/50 bg-violet-accent/15 text-ink"
                      : "border-border-subtle bg-canvas/55 text-ink-muted hover:text-ink",
                  )}
                >
                  {kind}
                </button>
              ))}
            </div>
          )}

          {activeTab === "unresolved" && graph_stats && (
            <div className="flex flex-wrap gap-2">
              <select
                aria-label="Filter unresolved calls by reason"
                value={unresolvedReasonFilter}
                onChange={(e) => {
                  setUnresolvedReasonFilter(e.target.value);
                  setPage(0);
                }}
                className="rounded-lg border border-border-subtle bg-canvas px-2.5 py-1.5 text-xs text-ink focus:border-amber-accent/50 focus:outline-none"
              >
                <option value="All">All reasons</option>
                {unresolvedReasons.map((r) => (
                  <option key={r} value={r}>
                    {r}
                  </option>
                ))}
              </select>
              <select
                aria-label="Filter unresolved calls by call kind"
                value={unresolvedKindFilter}
                onChange={(e) => {
                  setUnresolvedKindFilter(e.target.value);
                  setPage(0);
                }}
                className="rounded-lg border border-border-subtle bg-canvas px-2.5 py-1.5 text-xs text-ink focus:border-amber-accent/50 focus:outline-none"
              >
                <option value="All">All kinds</option>
                <option value="Free">Free</option>
                <option value="Method">Method</option>
                <option value="Complex">Complex</option>
              </select>
            </div>
          )}

          {activeTab === "skipped" && graph_stats && (
            <div className="flex flex-wrap gap-2">
              <select
                aria-label="Filter skipped changes by reason"
                value={skippedReasonFilter}
                onChange={(e) => {
                  setSkippedReasonFilter(e.target.value);
                  setPage(0);
                }}
                className="rounded-lg border border-border-subtle bg-canvas px-2.5 py-1.5 text-xs text-ink focus:border-cyan-accent/50 focus:outline-none"
              >
                <option value="All">All reasons</option>
                {skippedReasons.map((r) => (
                  <option key={r} value={r}>
                    {r}
                  </option>
                ))}
              </select>
              <select
                aria-label="Filter skipped changes by diff side"
                value={skippedSideFilter}
                onChange={(e) => {
                  setSkippedSideFilter(e.target.value);
                  setPage(0);
                }}
                className="rounded-lg border border-border-subtle bg-canvas px-2.5 py-1.5 text-xs text-ink focus:border-cyan-accent/50 focus:outline-none"
              >
                <option value="All">Both sides</option>
                <option value="Old">Old</option>
                <option value="New">New</option>
              </select>
            </div>
          )}
        </div>

        {/* Tab content */}
        {activeTab === "changed" && (
          <div className="space-y-6">
            {/* Changed files */}
            <div className="space-y-2.5">
              <h3 className="text-xs font-semibold uppercase tracking-wider text-ink-subtle">
                Changed Analyzed Files ({filteredFiles.length})
              </h3>
              {filteredFiles.length === 0 ? (
                activeResult.analysis_coverage?.analysis_status ===
                "NoSupportedFiles" ? (
                  <div className="space-y-2 rounded-xl border border-red-200 bg-red-50/70 p-4 text-xs text-red-900">
                    <p className="font-semibold">
                      0 analyzed source files —{" "}
                      {activeResult.analysis_coverage.total_changed_files}{" "}
                      changed file(s) are unsupported (
                      {formatUnsupportedExtensions(
                        activeResult.analysis_coverage,
                      )}
                      ).
                    </p>
                    <p className="text-red-800/90">
                      No supported source code was available for analysis. Risk
                      remains UNKNOWN and completeness remains 0%.
                    </p>
                    {activeResult.analysis_coverage.unsupported_files.length >
                      0 && (
                      <ul className="space-y-1 pt-1 font-mono text-[11px]">
                        {activeResult.analysis_coverage.unsupported_files.map(
                          (u) => (
                            <li key={`${u.status}:${u.old_path}:${u.new_path}`}>
                              [{u.status}] {u.new_path || u.old_path}
                            </li>
                          ),
                        )}
                      </ul>
                    )}
                  </div>
                ) : (
                  <p className="text-xs text-ink-muted">
                    No analyzed source files match your filter.
                  </p>
                )
              ) : (
                <div className="overflow-x-auto rounded-xl border border-border-subtle">
                  <table className="w-full min-w-[600px] text-left text-xs">
                    <thead className="border-b border-border-subtle bg-canvas/80 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                      <tr>
                        <th className="px-4 py-3">Status</th>
                        <th className="px-4 py-3">Path</th>
                        <th className="px-4 py-3">Old Ranges</th>
                        <th className="px-4 py-3">New Ranges</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-border-subtle/70">
                      {filteredFiles.map((f) => (
                        <tr
                          key={`${f.status}:${f.old_path}:${f.new_path}`}
                          className="bg-surface/50"
                        >
                          <td className="px-4 py-3">
                            <span
                              className={cn(
                                "rounded border px-1.5 py-0.5 text-[10px] font-medium",
                                fileStatusTone(f.status),
                              )}
                            >
                              {f.status}
                            </span>
                          </td>
                          <td className="px-4 py-3 font-mono text-ink">
                            {f.status === "Renamed" && f.old_path !== f.new_path
                              ? `${f.old_path} → ${f.new_path}`
                              : f.new_path || f.old_path}
                            {f.warnings.length > 0 && (
                              <div className="mt-1 space-y-0.5 text-[11px] text-amber-800">
                                {f.warnings.map((w) => (
                                  <div key={w}>⚠ {w}</div>
                                ))}
                              </div>
                            )}
                          </td>
                          <td className="px-4 py-3 font-mono text-[11px] text-ink-muted">
                            {f.old_ranges.length > 0
                              ? f.old_ranges
                                  .map((r) => `${r.start}-${r.end}`)
                                  .join(", ")
                              : "—"}
                          </td>
                          <td className="px-4 py-3 font-mono text-[11px] text-ink-muted">
                            {f.new_ranges.length > 0
                              ? f.new_ranges
                                  .map((r) => `${r.start}-${r.end}`)
                                  .join(", ")
                              : "—"}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>

            {/* Changed functions */}
            <div className="space-y-2.5">
              <h3 className="text-xs font-semibold uppercase tracking-wider text-ink-subtle">
                Changed Functions ({filteredFunctions.length})
              </h3>
              {filteredFunctions.length === 0 ? (
                <p className="text-xs text-ink-muted">
                  No changed functions match your filter.
                </p>
              ) : (
                <div className="overflow-x-auto rounded-xl border border-border-subtle">
                  <table className="w-full min-w-[520px] text-left text-xs">
                    <thead className="border-b border-border-subtle bg-canvas/80 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                      <tr>
                        <th className="px-4 py-3">Change</th>
                        <th className="px-4 py-3">Function</th>
                        <th className="px-4 py-3">File</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-border-subtle/70">
                      {filteredFunctions.map((fn) => (
                        <tr
                          key={`${fn.file}:${fn.name}:${fn.change_kind}`}
                          className="bg-surface/50"
                        >
                          <td className="px-4 py-3">
                            <span
                              className={cn(
                                "rounded border px-1.5 py-0.5 text-[10px] font-medium",
                                changeKindTone(fn.change_kind),
                              )}
                            >
                              {fn.change_kind}
                            </span>
                          </td>
                          <td className="px-4 py-3 font-mono font-medium text-ink">
                            {fn.name}
                          </td>
                          <td className="px-4 py-3">
                            <EvidenceCoord file={fn.file} />
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          </div>
        )}

        {activeTab === "matched" &&
          (!graph_stats ? (
            <p className="text-sm text-ink-muted">
              Graph analysis was skipped (<code className="font-mono">include_graph = false</code>).
            </p>
          ) : filteredMatched.length === 0 ? (
            <p className="text-sm text-ink-muted">
              No matched changed functions for this filter.
            </p>
          ) : (
            <div className="space-y-3">
              <div className="overflow-x-auto rounded-xl border border-border-subtle">
                <table className="w-full min-w-[660px] text-left text-xs">
                  <thead className="border-b border-border-subtle bg-canvas/80 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                    <tr>
                      <th className="px-4 py-3">Status</th>
                      <th className="px-4 py-3">Ownership</th>
                      <th className="px-4 py-3">Function / Symbol</th>
                      <th className="px-4 py-3">Location</th>
                      <th className="px-4 py-3 text-right">Evidence</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border-subtle/70">
                    {filteredMatched
                      .slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE)
                      .map((m) => (
                        <tr
                          key={`${m.file}:${m.fn_name}:${m.start_line}:${m.end_line}`}
                          onClick={() =>
                            openEvidence({ kind: "matched", item: m })
                          }
                          className="cursor-pointer bg-surface/50 transition-colors hover:bg-surface-elevated/80"
                        >
                          <td className="px-4 py-3">
                            <span
                              className={cn(
                                "rounded border px-1.5 py-0.5 text-[10px] font-medium",
                                matchTone(m.match_status),
                              )}
                            >
                              {m.match_status}
                            </span>
                          </td>
                          <td className="px-4 py-3 text-ink-secondary">
                            {m.ownership}
                          </td>
                          <td className="px-4 py-3 font-mono text-ink">
                            {m.matched_symbol?.display ?? m.fn_name}
                          </td>
                          <td className="px-4 py-3">
                            <EvidenceCoord
                              file={m.file}
                              startLine={m.start_line}
                              endLine={m.end_line}
                            />
                          </td>
                          <td className="px-4 py-3 text-right">
                            <span className="inline-flex items-center gap-1 text-sky-700">
                              Inspect
                              <ChevronRight className="h-3.5 w-3.5" />
                            </span>
                          </td>
                        </tr>
                      ))}
                  </tbody>
                </table>
              </div>
              <Pagination
                page={page}
                totalItems={filteredMatched.length}
                pageSize={PAGE_SIZE}
                onPageChange={setPage}
              />
            </div>
          ))}

        {activeTab === "direct" &&
          renderImpactedList(filteredDirect, "direct")}

        {activeTab === "indirect" &&
          renderImpactedList(filteredIndirect, "indirect")}

        {activeTab === "unresolved" &&
          (!graph_stats ? (
            <p className="text-sm text-ink-muted">
              Graph analysis was skipped (<code className="font-mono">include_graph = false</code>).
            </p>
          ) : filteredUnresolved.length === 0 ? (
            <p className="text-sm text-ink-muted">
              No unresolved calls match your filter.
            </p>
          ) : (
            <div className="space-y-3">
              <div className="overflow-x-auto rounded-xl border border-border-subtle">
                <table className="w-full min-w-[740px] text-left text-xs">
                  <thead className="border-b border-border-subtle bg-canvas/80 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                    <tr>
                      <th className="px-4 py-3">Reason</th>
                      <th className="px-4 py-3">Kind</th>
                      <th className="px-4 py-3">Caller</th>
                      <th className="px-4 py-3">Target</th>
                      <th className="px-4 py-3">Call Site</th>
                      <th className="px-4 py-3 text-right">Evidence</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border-subtle/70">
                    {filteredUnresolved
                      .slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE)
                      .map((u, idx) => {
                        const target =
                          u.path_prefix.length > 0
                            ? `${u.path_prefix.join("::")}::${u.callee_name}`
                            : u.callee_name || "(complex)";
                        return (
                          <tr
                            key={`${getSymbolIdentityKey(u.caller)}:${u.call_site.start_line}:${u.call_site.start_col}:${u.callee_name}:${idx}`}
                            onClick={() =>
                              openEvidence({ kind: "unresolved", item: u })
                            }
                            className="cursor-pointer bg-surface/50 transition-colors hover:bg-surface-elevated/80"
                          >
                            <td className="px-4 py-3">
                              <span className="rounded border border-amber-accent/35 bg-amber-accent/10 px-1.5 py-0.5 font-mono text-[10px] text-amber-800">
                                {u.reason}
                              </span>
                            </td>
                            <td className="px-4 py-3 text-ink-secondary">
                              {u.call_kind}
                            </td>
                            <td className="max-w-[220px] truncate px-4 py-3 font-mono text-ink">
                              {u.caller.display}
                            </td>
                            <td className="max-w-[180px] truncate px-4 py-3 font-mono text-amber-800">
                              {target}
                            </td>
                            <td className="px-4 py-3">
                              <CallSiteCoord callSite={u.call_site} />
                            </td>
                            <td className="px-4 py-3 text-right">
                              <span className="inline-flex items-center gap-1 text-amber-700">
                                Inspect
                                <ChevronRight className="h-3.5 w-3.5" />
                              </span>
                            </td>
                          </tr>
                        );
                      })}
                  </tbody>
                </table>
              </div>
              <Pagination
                page={page}
                totalItems={filteredUnresolved.length}
                pageSize={PAGE_SIZE}
                onPageChange={setPage}
              />
            </div>
          ))}

        {activeTab === "skipped" &&
          (!graph_stats ? (
            <p className="text-sm text-ink-muted">
              Graph analysis was skipped (<code className="font-mono">include_graph = false</code>).
            </p>
          ) : filteredSkipped.length === 0 ? (
            <p className="text-sm text-ink-muted">
              No skipped changes match your filter.
            </p>
          ) : (
            <div className="space-y-3">
              <div className="overflow-x-auto rounded-xl border border-border-subtle">
                <table className="w-full min-w-[600px] text-left text-xs">
                  <thead className="border-b border-border-subtle bg-canvas/80 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                    <tr>
                      <th className="px-4 py-3">Reason</th>
                      <th className="px-4 py-3">Side</th>
                      <th className="px-4 py-3">Function</th>
                      <th className="px-4 py-3">File</th>
                      <th className="px-4 py-3 text-right">Evidence</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border-subtle/70">
                    {filteredSkipped
                      .slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE)
                      .map((s, idx) => (
                        <tr
                          key={`${s.file}:${s.fn_name}:${s.side}:${s.reason}:${idx}`}
                          onClick={() =>
                            openEvidence({ kind: "skipped", item: s })
                          }
                          className="cursor-pointer bg-surface/50 transition-colors hover:bg-surface-elevated/80"
                        >
                          <td className="px-4 py-3">
                            <span className="rounded border border-slate-accent/35 bg-slate-accent/15 px-1.5 py-0.5 font-mono text-[10px] text-ink-secondary">
                              {s.reason}
                            </span>
                          </td>
                          <td className="px-4 py-3 text-ink-muted">{s.side}</td>
                          <td className="px-4 py-3 font-mono font-medium text-ink">
                            {s.fn_name}
                          </td>
                          <td className="px-4 py-3">
                            <EvidenceCoord file={s.file} />
                          </td>
                          <td className="px-4 py-3 text-right">
                            <span className="inline-flex items-center gap-1 text-sky-700">
                              Inspect
                              <ChevronRight className="h-3.5 w-3.5" />
                            </span>
                          </td>
                        </tr>
                      ))}
                  </tbody>
                </table>
              </div>
              <Pagination
                page={page}
                totalItems={filteredSkipped.length}
                pageSize={PAGE_SIZE}
                onPageChange={setPage}
              />
            </div>
          ))}

        {activeTab === "diagnostics" &&
          (!graph_stats ? (
            <p className="text-sm text-ink-muted">
              Graph analysis was skipped (<code className="font-mono">include_graph = false</code>).
            </p>
          ) : filteredDiagnostics.length === 0 ? (
            <p className="text-sm text-ink-muted">
              No module diagnostics reported.
            </p>
          ) : (
            <div className="overflow-x-auto rounded-xl border border-border-subtle">
              <table className="w-full min-w-[600px] text-left text-xs">
                <thead className="border-b border-border-subtle bg-canvas/80 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                  <tr>
                    <th className="px-4 py-3">Module</th>
                    <th className="px-4 py-3">Declaring File</th>
                    <th className="px-4 py-3">Status</th>
                    <th className="px-4 py-3 text-right">Evidence</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-border-subtle/70">
                  {filteredDiagnostics.map((d, idx) => (
                    <tr
                      key={`${d.crate_root_file}:${d.declaring_file}:${d.declared_name}:${idx}`}
                      onClick={() =>
                        openEvidence({ kind: "diagnostic", item: d })
                      }
                      className="cursor-pointer bg-surface/50 transition-colors hover:bg-surface-elevated/80"
                    >
                      <td className="px-4 py-3 font-mono font-medium text-ink">
                        mod {d.declared_name};
                      </td>
                      <td className="px-4 py-3">
                        <EvidenceCoord file={d.declaring_file} />
                      </td>
                      <td className="px-4 py-3 font-mono text-amber-800">
                        {d.status}
                      </td>
                      <td className="px-4 py-3 text-right">
                        <span className="inline-flex items-center gap-1 text-sky-700">
                          Inspect
                          <ChevronRight className="h-3.5 w-3.5" />
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ))}
      </section>

      {/* Risk factor statuses summary */}
      {risk_assessment && (
        <section className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
            <h3 className="text-sm font-semibold text-ink">
              Risk Factor Statuses
            </h3>
            <span className="text-[11px] text-ink-subtle">
              {risk_assessment.disclaimer}
            </span>
          </div>
          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
            {risk_assessment.factors.map((f) => (
              <div
                key={f.kind}
                className="rounded-xl border border-border-subtle bg-canvas/65 p-3.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate text-xs font-semibold text-ink">
                    {f.kind}
                  </span>
                  <span
                    className={cn(
                      "rounded border px-1.5 py-0.5 text-[10px] font-medium",
                      f.status === "Available"
                        ? "border-emerald-accent/30 bg-emerald-accent/10 text-emerald-700"
                        : f.status === "Partial"
                          ? "border-amber-accent/30 bg-amber-accent/10 text-amber-800"
                          : "border-slate-accent/35 bg-slate-accent/15 text-ink-muted",
                    )}
                  >
                    {f.status}
                  </span>
                </div>
                <div className="mt-2 flex items-baseline justify-between font-mono text-xs">
                  <span className="text-ink-subtle">
                    weight {f.base_weight}
                  </span>
                  <span className="text-ink">
                    {f.normalized_score === null
                      ? "N/A"
                      : `${f.normalized_score}/100`}
                  </span>
                </div>
                <div className="mt-1 text-[10px] text-ink-subtle">
                  {f.nature}
                </div>
              </div>
            ))}
          </div>
        </section>
      )}

      {/* Deduplicated caveats */}
      {caveats.length > 0 && (
        <section className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-ink">
            <AlertCircle className="h-4 w-4 text-amber-accent" />
            Caveats &amp; Disclaimers
          </div>
          <ul className="space-y-1.5 text-xs leading-relaxed text-ink-muted">
            {caveats.map((c) => (
              <li key={c} className="flex items-start gap-2">
                <span className="mt-1.5 h-1 w-1 shrink-0 rounded-full bg-amber-accent" />
                <span>{c}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
