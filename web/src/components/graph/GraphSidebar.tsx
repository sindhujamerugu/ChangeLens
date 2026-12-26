import {
  ChevronLeft,
  Compass,
  FileCode2,
  Layers,
  Search,
} from "lucide-react";
import { useMemo, useState } from "react";
import type { ChangeLensFlowNode } from "@/lib/graph-builder";
import type { GraphComponentMeta, GraphFileMeta } from "@/lib/graph-layout";
import { cn } from "@/lib/utils";

interface GraphSidebarProps {
  nodes: ChangeLensFlowNode[];
  components: GraphComponentMeta[];
  fileMetas: GraphFileMeta[];
  searchQuery: string;
  onSearchChange: (q: string) => void;
  activeComponentId: string | null;
  onSelectComponent: (comp: GraphComponentMeta) => void;
  onFocusNode: (nodeId: string) => void;
  selectedNodeId: string | null;
  activeFileFilter: string | null;
  onSelectFile: (file: string | null) => void;
  onCollapse: () => void;
}

type SidebarTab = "components" | "files" | "matches";

export function GraphSidebar({
  nodes,
  components,
  fileMetas,
  searchQuery,
  onSearchChange,
  activeComponentId,
  onSelectComponent,
  onFocusNode,
  selectedNodeId,
  activeFileFilter,
  onSelectFile,
  onCollapse,
}: GraphSidebarProps) {
  const [tab, setTab] = useState<SidebarTab>("components");

  const searchHits = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return [];
    return nodes
      .filter((n) => {
        const hay =
          `${n.data.label} ${n.data.subtitle} ${n.data.sourceFile} ${n.data.badge}`.toLowerCase();
        return hay.includes(q);
      })
      .slice(0, 60);
  }, [nodes, searchQuery]);

  const effectiveTab: SidebarTab =
    searchQuery.trim().length > 0 ? "matches" : tab;

  return (
    <aside
      aria-label="Graph navigation sidebar"
      className="surface-card flex h-full min-h-[420px] flex-col overflow-hidden rounded-2xl"
    >
      {/* Header */}
      <div className="flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-elevated/60 px-3.5 py-2.5">
        <div className="flex items-center gap-1.5 text-xs font-semibold text-ink">
          <Compass className="h-3.5 w-3.5 text-cyan-accent" />
          <span>Navigator</span>
        </div>
        <button
          type="button"
          onClick={onCollapse}
          aria-label="Collapse navigator panel"
          title="Collapse navigator panel"
          className="rounded-lg border border-border-subtle p-1 text-ink-muted transition-colors hover:bg-canvas hover:text-ink"
        >
          <ChevronLeft className="h-3.5 w-3.5" />
        </button>
      </div>

      {/* Search */}
      <div className="border-b border-border-subtle p-3">
        <div className="relative">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
          <input
            type="search"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            placeholder="Find function or file…"
            aria-label="Search functions or files"
            className="w-full rounded-lg border border-border-subtle bg-canvas/85 py-1.5 pl-8 pr-2.5 text-xs text-ink placeholder:text-ink-subtle focus:border-cyan-accent/55 focus:outline-none"
          />
        </div>

        {/* Sub-tabs */}
        <div className="mt-2.5 grid grid-cols-2 gap-1 rounded-lg border border-border-subtle bg-canvas/70 p-0.5 text-[10px]">
          <button
            type="button"
            onClick={() => setTab("components")}
            className={cn(
              "inline-flex items-center justify-center gap-1 rounded-md py-1 font-medium transition-colors",
              effectiveTab === "components"
                ? "bg-surface-elevated text-ink"
                : "text-ink-muted hover:text-ink-secondary",
            )}
          >
            <Layers className="h-3 w-3" />
            <span>Clusters ({components.length})</span>
          </button>
          <button
            type="button"
            onClick={() => setTab("files")}
            className={cn(
              "inline-flex items-center justify-center gap-1 rounded-md py-1 font-medium transition-colors",
              effectiveTab === "files"
                ? "bg-surface-elevated text-ink"
                : "text-ink-muted hover:text-ink-secondary",
            )}
          >
            <FileCode2 className="h-3 w-3" />
            <span>Files ({fileMetas.length})</span>
          </button>
        </div>
      </div>

      {/* Scrollable list */}
      <div className="flex-1 overflow-y-auto p-2.5">
        {effectiveTab === "matches" ? (
          <div className="space-y-1">
            <div className="px-1.5 pb-1 text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
              Matches ({searchHits.length})
            </div>
            {searchHits.length === 0 ? (
              <p className="px-2 py-4 text-center text-[11px] text-ink-muted">
                No nodes match “{searchQuery}”.
              </p>
            ) : (
              searchHits.map((n) => (
                <button
                  key={n.id}
                  type="button"
                  onClick={() => onFocusNode(n.id)}
                  className={cn(
                    "w-full rounded-lg border px-2.5 py-2 text-left transition-colors",
                    selectedNodeId === n.id
                      ? "border-cyan-accent/55 bg-cyan-accent/12"
                      : "border-transparent hover:border-border-subtle hover:bg-canvas/70",
                  )}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate font-mono text-[11px] font-semibold text-ink">
                      {n.data.label}
                    </span>
                    <span className="shrink-0 font-mono text-[9px] text-ink-subtle">
                      {n.data.badge}
                    </span>
                  </div>
                  <div className="truncate font-mono text-[9.5px] text-ink-muted">
                    {n.data.sourceFile}
                  </div>
                </button>
              ))
            )}
          </div>
        ) : effectiveTab === "components" ? (
          <div className="space-y-1">
            {components.length === 0 ? (
              <p className="px-2 py-4 text-center text-[11px] text-ink-muted">
                No connected components visible.
              </p>
            ) : (
              components.map((comp) => {
                const active = activeComponentId === comp.id;
                return (
                  <button
                    key={comp.id}
                    type="button"
                    onClick={() => onSelectComponent(comp)}
                    className={cn(
                      "w-full rounded-lg border px-2.5 py-2 text-left transition-colors",
                      active
                        ? "border-cyan-accent/55 bg-cyan-accent/12"
                        : "border-border-subtle/50 bg-canvas/45 hover:border-border-strong hover:bg-canvas/80",
                    )}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className="truncate font-mono text-[11px] font-semibold text-ink"
                        title={comp.label}
                      >
                        #{comp.index + 1} · {comp.label}
                      </span>
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 font-mono text-[9.5px] text-ink-muted">
                      <span>{comp.nodeCount} nodes</span>
                      <span>·</span>
                      <span>{comp.edgeCount} edges</span>
                      {comp.changedCount > 0 && (
                        <>
                          <span>·</span>
                          <span className="text-cyan-300">
                            {comp.changedCount} chg
                          </span>
                        </>
                      )}
                    </div>
                  </button>
                );
              })
            )}
          </div>
        ) : (
          <div className="space-y-1">
            {activeFileFilter && (
              <button
                type="button"
                onClick={() => onSelectFile(null)}
                className="mb-1.5 w-full rounded-lg border border-cyan-accent/40 bg-cyan-accent/10 px-2.5 py-1.5 text-[10px] font-medium text-cyan-200 hover:bg-cyan-accent/20"
              >
                Clear file highlight ({activeFileFilter})
              </button>
            )}
            {fileMetas.map((fm) => {
              const active = activeFileFilter === fm.file;
              return (
                <button
                  key={fm.file}
                  type="button"
                  onClick={() => onSelectFile(active ? null : fm.file)}
                  className={cn(
                    "w-full rounded-lg border px-2.5 py-2 text-left transition-colors",
                    active
                      ? "border-cyan-accent/55 bg-cyan-accent/12"
                      : "border-transparent hover:border-border-subtle hover:bg-canvas/70",
                  )}
                >
                  <div className="truncate font-mono text-[11px] text-ink-secondary">
                    {fm.file}
                  </div>
                  <div className="mt-0.5 font-mono text-[9.5px] text-ink-subtle">
                    {fm.nodeCount} nodes
                    {fm.changedCount > 0 ? (
                      <span className="text-cyan-300">
                        {" "}
                        · {fm.changedCount} changed
                      </span>
                    ) : null}
                  </div>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </aside>
  );
}