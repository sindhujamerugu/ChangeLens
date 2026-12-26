import {
  AlertTriangle,
  ArrowDownLeft,
  ArrowUpRight,
  Crosshair,
  ExternalLink,
  Info,
  MousePointerClick,
  X,
} from "lucide-react";
import { useState } from "react";
import { DependencyPathView } from "@/components/evidence/DependencyPathView";
import {
  CallSiteCoord,
  EvidenceCoord,
} from "@/components/evidence/EvidenceCoord";
import { SymbolIdentityPanel } from "@/components/evidence/SymbolIdentityPanel";
import type {
  ChangeLensFlowNode,
  NodeRelationEntry,
  NodeRelations,
} from "@/lib/graph-builder";
import { cn, getSymbolIdentityKey } from "@/lib/utils";
import type { SelectedEvidence } from "@/types/evidence";

type InspectorTab = "overview" | "callers" | "callees" | "evidence";

interface NodeInspectorProps {
  selectedNode: ChangeLensFlowNode | null;
  relations: NodeRelations | null;
  onSelectNode: (nodeId: string) => void;
  onFocusNode?: (nodeId: string) => void;
  onClearSelection: () => void;
  onOpenEvidence: (evidence: SelectedEvidence) => void;
  onJumpToUnresolved?: () => void;
  totalUnresolvedCount: number;
}

const CATEGORY_BADGE: Record<
  ChangeLensFlowNode["data"]["category"],
  { label: string; className: string }
> = {
  changed: {
    label: "Changed Function",
    className: "border-cyan-accent/40 bg-cyan-accent/15 text-cyan-200",
  },
  isolated: {
    label: "Isolated Changed",
    className:
      "border-dashed border-cyan-accent/45 bg-cyan-accent/10 text-cyan-200",
  },
  direct: {
    label: "Direct Impact",
    className: "border-orange-accent/45 bg-orange-accent/15 text-orange-200",
  },
  indirect: {
    label: "Indirect Impact",
    className: "border-violet-accent/45 bg-violet-accent/15 text-violet-200",
  },
  entry: {
    label: "Entry Point",
    className: "border-emerald-accent/45 bg-emerald-accent/12 text-emerald-200",
  },
  test: {
    label: "Test Function",
    className:
      "border-dashed border-blue-accent/45 bg-blue-accent/10 text-blue-200",
  },
  unchanged: {
    label: "Unchanged Dependency",
    className: "border-border-strong bg-surface-elevated text-ink-secondary",
  },
  sink: {
    label: "Multi-Target Sink",
    className:
      "border-dashed border-violet-accent/55 bg-violet-accent/15 text-violet-200",
  },
  unresolved: {
    label: "Unresolved Call",
    className: "border-amber-accent/45 bg-amber-accent/12 text-amber-200",
  },
  intermediate: {
    label: "Call Path Step",
    className: "border-border-strong bg-surface-elevated text-ink-secondary",
  },
};

function RelationButton({
  entry,
  onSelect,
}: {
  entry: NodeRelationEntry;
  onSelect: () => void;
}) {
  const tone = CATEGORY_BADGE[entry.node.data.category];
  return (
    <button
      type="button"
      onClick={onSelect}
      className="w-full rounded-xl border border-border-subtle bg-canvas/65 p-2.5 text-left transition-colors hover:border-cyan-accent/45 hover:bg-surface-elevated/80"
    >
      <div className="flex items-center justify-between gap-2">
        <span className="truncate font-mono text-xs font-semibold text-ink">
          {entry.node.data.label}
        </span>
        <span
          className={cn(
            "shrink-0 rounded border px-1.5 py-0.5 font-mono text-[9px]",
            tone.className,
          )}
        >
          {entry.hops === 1 ? "1 hop" : `${entry.hops} hops`}
        </span>
      </div>
      <div className="mt-1 truncate font-mono text-[10px] text-ink-muted">
        {entry.node.data.sourceFile}
      </div>
      {entry.callSite && (
        <div className="mt-1.5 font-mono text-[10px] text-cyan-300/90">
          {entry.callSite.file}:{entry.callSite.start_line}:
          {entry.callSite.start_col}
        </div>
      )}
    </button>
  );
}

export function NodeInspector({
  selectedNode,
  relations,
  onSelectNode,
  onFocusNode,
  onClearSelection,
  onOpenEvidence,
  onJumpToUnresolved,
  totalUnresolvedCount,
}: NodeInspectorProps) {
  const [tab, setTab] = useState<InspectorTab>("overview");

  if (!selectedNode || !relations) {
    return (
      <aside className="surface-card flex h-full min-h-[280px] flex-col justify-between rounded-2xl p-5">
        <div className="space-y-4">
          <div className="flex items-center gap-2 text-sm font-semibold text-ink">
            <MousePointerClick className="h-4 w-4 text-cyan-accent" />
            <span>Node Inspector</span>
          </div>
          <p className="text-xs leading-relaxed text-ink-muted">
            Select any node on the dependency canvas to inspect its source
            location, verified callers, callees, dependency path, and copyable
            evidence.
          </p>

          <div className="space-y-2 rounded-xl border border-border-subtle bg-canvas/60 p-3.5 text-[11px] text-ink-secondary">
            <div className="font-semibold text-ink">Reading the graph</div>
            <ul className="space-y-1.5 text-ink-muted">
              <li>• Left to right traces impact propagation outward.</li>
              <li>
                • Arrows strictly preserve{" "}
                <code className="font-mono text-ink-secondary">
                  caller → callee
                </code>{" "}
                direction.
              </li>
              <li>• Dashed edges never invent unverified targets.</li>
            </ul>
          </div>
        </div>

        {totalUnresolvedCount > 0 && onJumpToUnresolved && (
          <button
            type="button"
            onClick={onJumpToUnresolved}
            className="mt-5 flex w-full items-center justify-between gap-2 rounded-xl border border-amber-accent/35 bg-amber-accent/10 px-3.5 py-2.5 text-left text-xs font-medium text-amber-200 transition-colors hover:border-amber-accent/60 hover:bg-amber-accent/15"
          >
            <span className="inline-flex items-center gap-2">
              <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
              <span>
                {totalUnresolvedCount.toLocaleString()} unresolved calls
              </span>
            </span>
            <span className="text-[11px] opacity-90">Inspect →</span>
          </button>
        )}
      </aside>
    );
  }

  const badge = CATEGORY_BADGE[selectedNode.data.category];
  const ev = selectedNode.data.evidence;
  const lineRange =
    ev?.kind === "impacted" || ev?.kind === "matched"
      ? { start: ev.item.start_line, end: ev.item.end_line }
      : null;

  const tabs: { id: InspectorTab; label: string; count?: number }[] = [
    { id: "overview", label: "Overview" },
    {
      id: "callers",
      label: "Callers",
      count: relations.directCallers.length + relations.indirectCallers.length,
    },
    {
      id: "callees",
      label: "Callees",
      count:
        relations.directCallees.length + relations.unresolvedFromCaller.length,
    },
    { id: "evidence", label: "Evidence" },
  ];

  return (
    <aside
      aria-label="Selected node inspector"
      className="surface-card flex h-full flex-col overflow-hidden rounded-2xl"
    >
      {/* Inspector Header */}
      <div className="border-b border-border-subtle bg-surface-elevated/60 p-4">
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0 space-y-1.5">
            <div className="flex flex-wrap items-center gap-1.5">
              <span
                className={cn(
                  "rounded-md border px-2 py-0.5 text-[10px] font-semibold",
                  badge.className,
                )}
              >
                {badge.label}
              </span>
              {selectedNode.data.hopDistance !== undefined &&
                selectedNode.data.hopDistance > 0 && (
                  <span className="rounded-md border border-border-subtle bg-canvas/80 px-1.5 py-0.5 font-mono text-[10px] text-ink-secondary">
                    {selectedNode.data.hopDistance}{" "}
                    {selectedNode.data.hopDistance === 1 ? "hop" : "hops"}
                  </span>
                )}
            </div>
            <h3
              className="truncate font-mono text-sm font-bold text-ink"
              title={selectedNode.data.subtitle}
            >
              {selectedNode.data.label}
            </h3>
            <p
              className="truncate font-mono text-[11px] text-ink-muted"
              title={selectedNode.data.sourceFile}
            >
              {selectedNode.data.sourceFile}
            </p>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            {onFocusNode && (
              <button
                type="button"
                onClick={() => onFocusNode(selectedNode.id)}
                aria-label="Focus selected node on canvas"
                title="Focus node on canvas"
                className="rounded-lg border border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-canvas hover:text-cyan-200"
              >
                <Crosshair className="h-3.5 w-3.5" />
              </button>
            )}
            <button
              type="button"
              onClick={onClearSelection}
              aria-label="Close node inspector"
              className="rounded-lg border border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-canvas hover:text-ink"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>

        {/* Tabs */}
        <div
          role="tablist"
          aria-label="Node details tabs"
          className="mt-3 flex gap-1 rounded-xl border border-border-subtle bg-canvas/70 p-1"
        >
          {tabs.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={tab === t.id}
              onClick={() => setTab(t.id)}
              className={cn(
                "flex-1 rounded-lg px-2 py-1.5 text-[11px] font-medium transition-colors",
                tab === t.id
                  ? "bg-surface-elevated text-ink shadow-sm"
                  : "text-ink-muted hover:text-ink-secondary",
              )}
            >
              <span>{t.label}</span>
              {t.count !== undefined && (
                <span className="ml-1 font-mono text-[10px] opacity-75">
                  {t.count}
                </span>
              )}
            </button>
          ))}
        </div>
      </div>

      {/* Tab Body */}
      <div className="flex-1 space-y-4 overflow-y-auto p-4 lg:max-h-[470px]">
        {tab === "overview" && (
          <div className="space-y-4">
            {/* Location */}
            <div className="space-y-1.5">
              <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                Source Location
              </div>
              {selectedNode.data.symbol ? (
                <EvidenceCoord
                  file={selectedNode.data.symbol.file}
                  startLine={lineRange?.start}
                  endLine={lineRange?.end}
                />
              ) : ev?.kind === "unresolved" ? (
                <CallSiteCoord callSite={ev.item.call_site} />
              ) : (
                <p className="font-mono text-xs text-ink-secondary">
                  {selectedNode.data.sourceFile}
                </p>
              )}
            </div>

            {/* Metadata grid (strictly API-supplied fields) */}
            <div className="grid grid-cols-2 gap-2.5 text-xs">
              <div className="rounded-xl border border-border-subtle bg-canvas/65 p-2.5">
                <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                  Direct Callers
                </div>
                <div className="mt-1 font-mono text-base font-semibold text-orange-200">
                  {relations.directCallers.length}
                </div>
              </div>
              <div className="rounded-xl border border-border-subtle bg-canvas/65 p-2.5">
                <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                  Indirect Callers
                </div>
                <div className="mt-1 font-mono text-base font-semibold text-violet-200">
                  {relations.indirectCallers.length}
                </div>
              </div>

              {ev?.kind === "matched" && (
                <>
                  <div className="rounded-xl border border-border-subtle bg-canvas/65 p-2.5">
                    <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                      Match Status
                    </div>
                    <div className="mt-1 font-mono font-semibold text-cyan-200">
                      {ev.item.match_status}
                    </div>
                  </div>
                  <div className="rounded-xl border border-border-subtle bg-canvas/65 p-2.5">
                    <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                      Ownership
                    </div>
                    <div className="mt-1 font-mono font-semibold text-ink">
                      {ev.item.ownership}
                    </div>
                  </div>
                </>
              )}

              {selectedNode.data.symbol && (
                <div className="col-span-2 rounded-xl border border-border-subtle bg-canvas/65 p-2.5">
                  <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                    Crate Resolution Confidence
                  </div>
                  <div className="mt-1 font-mono font-semibold text-ink-secondary">
                    {selectedNode.data.symbol.crate_confidence}
                  </div>
                </div>
              )}

              {ev?.kind === "unresolved" && (
                <div className="col-span-2 rounded-xl border border-amber-accent/35 bg-amber-accent/10 p-2.5">
                  <div className="text-[10px] uppercase tracking-wider text-amber-200/80">
                    Unresolved Reason
                  </div>
                  <div className="mt-1 font-mono font-semibold text-amber-200">
                    {ev.item.reason} ({ev.item.call_kind})
                  </div>
                </div>
              )}
            </div>

            {selectedNode.data.category === "sink" && (
              <div className="flex items-start gap-2 rounded-xl border border-dashed border-violet-accent/45 bg-violet-accent/10 p-3 text-[11px] leading-relaxed text-violet-100">
                <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-violet-accent" />
                <span>
                  This neutral sink represents{" "}
                  <strong>{selectedNode.data.targetCount}</strong> matched
                  changed functions. Because the API omits which specific target
                  each final hop calls, ChangeLens never guesses an edge.
                </span>
              </div>
            )}

            {ev?.kind === "impacted" && (
              <div className="space-y-2">
                <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                  Dependency Path
                </div>
                <DependencyPathView
                  steps={ev.item.path_to_changed}
                  hopDistance={ev.item.hop_distance}
                />
              </div>
            )}

            {ev && (
              <button
                type="button"
                onClick={() => onOpenEvidence(ev)}
                className="inline-flex w-full items-center justify-center gap-1.5 rounded-xl border border-cyan-accent/40 bg-cyan-accent/10 px-3 py-2 text-xs font-medium text-cyan-200 transition-colors hover:bg-cyan-accent/20"
              >
                <ExternalLink className="h-3.5 w-3.5" />
                <span>Open Full Evidence Drawer</span>
              </button>
            )}
          </div>
        )}

        {tab === "callers" && (
          <div className="space-y-4">
            <div className="space-y-2">
              <div className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-orange-300">
                <ArrowDownLeft className="h-3 w-3" />
                <span>Direct Callers ({relations.directCallers.length})</span>
              </div>
              {relations.directCallers.length === 0 ? (
                <p className="rounded-xl border border-border-subtle bg-canvas/55 p-3 text-[11px] text-ink-muted">
                  No direct callers appear in the visible impact subgraph.
                </p>
              ) : (
                <div className="space-y-2">
                  {relations.directCallers.map((entry) => (
                    <RelationButton
                      key={entry.node.id}
                      entry={entry}
                      onSelect={() => onSelectNode(entry.node.id)}
                    />
                  ))}
                </div>
              )}
            </div>

            <div className="space-y-2">
              <div className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-violet-300">
                <ArrowDownLeft className="h-3 w-3" />
                <span>
                  Indirect Callers ({relations.indirectCallers.length})
                </span>
              </div>
              {relations.indirectCallers.length === 0 ? (
                <p className="rounded-xl border border-border-subtle bg-canvas/55 p-3 text-[11px] text-ink-muted">
                  No indirect callers (2+ hops) in the visible impact subgraph.
                </p>
              ) : (
                <div className="space-y-2">
                  {relations.indirectCallers.map((entry) => (
                    <RelationButton
                      key={entry.node.id}
                      entry={entry}
                      onSelect={() => onSelectNode(entry.node.id)}
                    />
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

        {tab === "callees" && (
          <div className="space-y-4">
            <div className="space-y-2">
              <div className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-cyan-300">
                <ArrowUpRight className="h-3 w-3" />
                <span>
                  Resolved Callees ({relations.directCallees.length})
                </span>
              </div>
              {relations.directCallees.length === 0 ? (
                <p className="rounded-xl border border-border-subtle bg-canvas/55 p-3 text-[11px] text-ink-muted">
                  No resolved outgoing callees appear in the returned impact
                  subgraph. (Full repository call edges are not exposed by the
                  API.)
                </p>
              ) : (
                <div className="space-y-2">
                  {relations.directCallees.map((entry) => (
                    <RelationButton
                      key={entry.node.id}
                      entry={entry}
                      onSelect={() => onSelectNode(entry.node.id)}
                    />
                  ))}
                </div>
              )}
            </div>

            {relations.unresolvedFromCaller.length > 0 && (
              <div className="space-y-2">
                <div className="flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-amber-300">
                  <AlertTriangle className="h-3 w-3" />
                  <span>
                    Unresolved Outgoing (
                    {relations.unresolvedFromCaller.length})
                  </span>
                </div>
                <div className="space-y-1.5">
                  {relations.unresolvedFromCaller.slice(0, 12).map((u, idx) => {
                    const target =
                      u.path_prefix.length > 0
                        ? `${u.path_prefix.join("::")}::${u.callee_name}`
                        : u.callee_name || "(complex)";
                    return (
                      <button
                        key={`${getSymbolIdentityKey(u.caller)}:${u.call_site.start_line}:${u.call_site.start_col}:${idx}`}
                        type="button"
                        onClick={() =>
                          onOpenEvidence({ kind: "unresolved", item: u })
                        }
                        className="w-full rounded-xl border border-dashed border-amber-accent/35 bg-amber-accent/5 p-2.5 text-left transition-colors hover:border-amber-accent/60"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="truncate font-mono text-[11px] font-medium text-amber-200">
                            {target}
                          </span>
                          <span className="shrink-0 font-mono text-[9px] text-ink-subtle">
                            {u.reason}
                          </span>
                        </div>
                        <div className="mt-1 truncate font-mono text-[10px] text-ink-muted">
                          {u.call_site.file}:{u.call_site.start_line}:
                          {u.call_site.start_col}
                        </div>
                      </button>
                    );
                  })}
                  {relations.unresolvedFromCaller.length > 12 && (
                    <p className="text-[10px] text-ink-subtle">
                      Showing first 12 of{" "}
                      {relations.unresolvedFromCaller.length} unresolved calls
                      from this function.
                    </p>
                  )}
                </div>
              </div>
            )}
          </div>
        )}

        {tab === "evidence" && (
          <div className="space-y-4">
            {selectedNode.data.symbol ? (
              <SymbolIdentityPanel
                symbol={selectedNode.data.symbol}
                title="Symbol Identity"
              />
            ) : (
              <div className="rounded-xl border border-border-subtle bg-canvas/65 p-3 text-xs text-ink-muted">
                No single symbol identity is attached to this node.
              </div>
            )}

            {ev?.kind === "impacted" && (
              <DependencyPathView
                steps={ev.item.path_to_changed}
                hopDistance={ev.item.hop_distance}
              />
            )}

            {ev?.kind === "unresolved" && (
              <div className="space-y-2">
                <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                  Call-Site Coordinate
                </div>
                <CallSiteCoord callSite={ev.item.call_site} />
                <div className="rounded-xl border border-amber-accent/35 bg-amber-accent/10 p-3 text-[11px] text-amber-100">
                  Reason: <strong className="font-mono">{ev.item.reason}</strong>{" "}
                  · Call kind:{" "}
                  <strong className="font-mono">{ev.item.call_kind}</strong>
                </div>
              </div>
            )}

            <div className="flex items-start gap-2 rounded-xl border border-border-subtle bg-canvas/55 p-3 text-[10px] leading-relaxed text-ink-subtle">
              <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" />
              <span>
                Raw source snippets are not returned by the backend API. Click
                any coordinate badge to copy the committed Git location.
              </span>
            </div>
          </div>
        )}
      </div>
    </aside>
  );
}