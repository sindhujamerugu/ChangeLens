import "@xyflow/react/dist/style.css";
import {
  Background,
  BackgroundVariant,
  MiniMap,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  type Node,
  type NodeMouseHandler,
} from "@xyflow/react";
import {
  AlertTriangle,
  ArrowRight,
  Crosshair,
  Eye,
  EyeOff,
  FolderKanban,
  GitBranch,
  Info,
  Layers,
  Map as MapIcon,
  Maximize2,
  Minimize2,
  Network,
  PanelLeft,
  PanelRight,
  RotateCcw,
  Scan,
  Search,
  Tag,
  Target,
  Unlink,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { DependencyEdge } from "@/components/graph/DependencyEdge";
import {
  FileGroupNode,
  type FileGroupFlowNode,
} from "@/components/graph/FileGroupNode";
import { FunctionNode } from "@/components/graph/FunctionNode";
import { GraphLegend } from "@/components/graph/GraphLegend";
import { GraphSidebar } from "@/components/graph/GraphSidebar";
import { ImpactInsights } from "@/components/graph/ImpactInsights";
import { ImpactMetricsBar } from "@/components/graph/ImpactMetricsBar";
import { IsolatedNodesView } from "@/components/graph/IsolatedNodesView";
import { NodeInspector } from "@/components/graph/NodeInspector";
import { UnresolvedCallsView } from "@/components/graph/UnresolvedCallsView";
import { AnalysisCoverageBanner } from "@/components/shared/AnalysisCoverageBanner";
import { useWorkspace } from "@/context/WorkspaceContext";
import {
  buildFullDependencyGraph,
  buildImpactGraph,
  classifyIsolatedChanged,
  computeNodeRelations,
  generateExplorerInsights,
  MAX_FULL_GRAPH_EDGES,
  MAX_UNRESOLVED_GRAPH_NODES,
  type ChangeLensFlowNode,
  type ExplorerViewMode,
} from "@/lib/graph-builder";
import {
  COMPACT_NODE_HEIGHT,
  COMPACT_NODE_WIDTH,
  type GraphComponentMeta,
} from "@/lib/graph-layout";
import { cn } from "@/lib/utils";

const nodeTypes = { functionNode: FunctionNode, fileGroup: FileGroupNode };
const edgeTypes = { dependencyEdge: DependencyEdge };

function ExplorerCanvas() {
  const { activeResult, openEvidence } = useWorkspace();
  const { fitView, fitBounds, setCenter, zoomIn, zoomOut } = useReactFlow();

  const [viewMode, setViewMode] = useState<ExplorerViewMode>("impact-paths");
  const [showChanged, setShowChanged] = useState(true);
  const [showDirect, setShowDirect] = useState(true);
  const [showIndirect, setShowIndirect] = useState(true);
  const [showTests, setShowTests] = useState(true);
  const [showUnchanged, setShowUnchanged] = useState(true);
  const [showUnresolvedOverlay, setShowUnresolvedOverlay] = useState(false);
  const [hideIsolated, setHideIsolated] = useState(true);
  const [showFileGroups, setShowFileGroups] = useState(true);
  const [showMinimap, setShowMinimap] = useState(true);
  const [showEdgeLabels, setShowEdgeLabels] = useState(false);
  const [leftOpen, setLeftOpen] = useState(false);
  const [rightOpen, setRightOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [activeFileFilter, setActiveFileFilter] = useState<string | null>(null);
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [activeComponentId, setActiveComponentId] = useState<string | null>(
    null,
  );
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [layoutEpoch, setLayoutEpoch] = useState(0);

  const didMountRef = useRef(false);

  const switchMode = (mode: ExplorerViewMode) => {
    setViewMode(mode);
    setSelectedNodeId(null);
    setActiveComponentId(null);
    setActiveFileFilter(null);
    if (mode === "impact-paths") {
      setHideIsolated(true);
      setShowUnresolvedOverlay(false);
      setShowChanged(true);
      setShowDirect(true);
      setShowIndirect(true);
    } else if (mode === "full") {
      setHideIsolated(true);
      setShowChanged(true);
      setShowDirect(true);
      setShowIndirect(true);
      setShowTests(true);
      setShowUnchanged(true);
    }
  };

  useEffect(() => {
    if (!isFullscreen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setIsFullscreen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isFullscreen]);

  const built = useMemo(() => {
    if (!activeResult) return null;
    void layoutEpoch;
    const opts = {
      showChanged,
      showDirect,
      showIndirect,
      showTests,
      showUnchanged,
      showUnresolved:
        viewMode === "unresolved" || viewMode === "isolated"
          ? false
          : showUnresolvedOverlay,
      hideIsolated,
      emitFileGroups: showFileGroups,
      searchQuery,
    };
    return viewMode === "full"
      ? buildFullDependencyGraph(activeResult, opts)
      : buildImpactGraph(activeResult, opts);
  }, [
    activeResult,
    hideIsolated,
    layoutEpoch,
    searchQuery,
    showChanged,
    showDirect,
    showFileGroups,
    showIndirect,
    showTests,
    showUnchanged,
    showUnresolvedOverlay,
    viewMode,
  ]);

  useEffect(() => {
    if (!didMountRef.current) {
      didMountRef.current = true;
      return;
    }
    if (viewMode === "unresolved" || viewMode === "isolated") return;
    const timer = window.setTimeout(() => {
      void fitView({ padding: 0.12, duration: 200 });
    }, 60);
    return () => window.clearTimeout(timer);
    // `viewMode` and `layoutEpoch` remount ReactFlow via `key`, which runs `fitView` automatically.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fitView, hideIsolated, isFullscreen, showUnresolvedOverlay]);

  const isolatedEntries = useMemo(() => {
    if (!activeResult) return [];
    return classifyIsolatedChanged(activeResult);
  }, [activeResult]);

  const isolatedBreakdown = useMemo(() => {
    let testCount = 0;
    let sameRangeCount = 0;
    let entryCount = 0;
    for (const e of isolatedEntries) {
      if (e.reason === "test-function") testCount += 1;
      else if (e.reason === "callers-also-changed") sameRangeCount += 1;
      else if (e.reason === "entry-point") entryCount += 1;
    }
    return { testCount, sameRangeCount, entryCount };
  }, [isolatedEntries]);

  const insights = useMemo(() => {
    if (!activeResult || !built) return [];
    return generateExplorerInsights(activeResult, built);
  }, [activeResult, built]);

  const selectedNode = useMemo(() => {
    if (!built || !selectedNodeId) return null;
    return built.nodes.find((n) => n.id === selectedNodeId) ?? null;
  }, [built, selectedNodeId]);

  const selectedRelations = useMemo(() => {
    if (!activeResult || !built || !selectedNode) return null;
    return computeNodeRelations(
      selectedNode,
      built.nodes,
      built.edges,
      activeResult,
    );
  }, [activeResult, built, selectedNode]);

  const focusNode = useCallback(
    (nodeId: string) => {
      if (!built) return;
      const target = built.nodes.find((n) => n.id === nodeId);
      if (!target) return;
      setSelectedNodeId(nodeId);
      setRightOpen(true);
      const comp = built.components.find((c) => c.nodeIds.includes(nodeId));
      if (comp) setActiveComponentId(comp.id);
      void setCenter(
        target.position.x + COMPACT_NODE_WIDTH / 2,
        target.position.y + COMPACT_NODE_HEIGHT / 2,
        { zoom: 1.0, duration: 280 },
      );
    },
    [built, setCenter],
  );

  const fitComponent = useCallback(
    (comp: GraphComponentMeta) => {
      setActiveComponentId(comp.id);
      void fitBounds(comp.bounds, { padding: 0.16, duration: 280 });
    },
    [fitBounds],
  );

  const handleFitSelectedComponent = useCallback(() => {
    if (!built) return;
    const comp =
      (selectedNodeId
        ? built.components.find((c) => c.nodeIds.includes(selectedNodeId))
        : null) ??
      (activeComponentId
        ? built.components.find((c) => c.id === activeComponentId)
        : null) ??
      built.components[0];
    if (comp) fitComponent(comp);
  }, [activeComponentId, built, fitComponent, selectedNodeId]);

  if (!activeResult) {
    return (
      <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
        <div className="flex h-11 w-11 items-center justify-center rounded-xl border border-cyan-accent/35 bg-cyan-accent/10 text-sky-800">
          <Network className="h-5 w-5" />
        </div>
        <div className="max-w-xl space-y-1.5">
          <h2 className="text-xl font-semibold text-ink">
            Dependency Explorer
          </h2>
          <p className="text-sm leading-relaxed text-ink-muted">
            Run a real repository analysis first to visualize verified
            dependencies and impact paths. ChangeLens never displays mock graphs
            or invents relationships.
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

  if (!activeResult.graph_stats || !built) {
    return (
      <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
        <Info className="h-7 w-7 text-ink-muted" />
        <div className="max-w-xl space-y-1.5">
          <h2 className="text-xl font-semibold text-ink">
            Graph Analysis Was Skipped
          </h2>
          <p className="text-sm leading-relaxed text-ink-muted">
            This analysis ran with{" "}
            <code className="font-mono text-ink-secondary">
              include_graph = false
            </code>
            . Re-run from the Workspace with Dependency Graph enabled.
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

  const { graph_stats } = activeResult;
  const activeSelectedId = selectedNode?.id ?? null;

  // Highlight full upstream & downstream resolved dependency chain when a node is selected.
  const { highlightedNodeIds, highlightedEdgeIds } = (() => {
    const nodeIds = new Set<string>();
    const edgeIds = new Set<string>();
    if (!activeSelectedId) {
      return { highlightedNodeIds: nodeIds, highlightedEdgeIds: edgeIds };
    }
    nodeIds.add(activeSelectedId);

    const forwardQueue = [activeSelectedId];
    const visitedForward = new Set([activeSelectedId]);
    while (forwardQueue.length > 0) {
      const cur = forwardQueue.shift()!;
      for (const edge of built.edges) {
        if (edge.source === cur && edge.data?.edgeKind !== "unresolved") {
          edgeIds.add(edge.id);
          nodeIds.add(edge.target);
          if (!visitedForward.has(edge.target)) {
            visitedForward.add(edge.target);
            forwardQueue.push(edge.target);
          }
        }
      }
    }

    const backQueue = [activeSelectedId];
    const visitedBack = new Set([activeSelectedId]);
    while (backQueue.length > 0) {
      const cur = backQueue.shift()!;
      for (const edge of built.edges) {
        if (edge.target === cur && edge.data?.edgeKind !== "unresolved") {
          edgeIds.add(edge.id);
          nodeIds.add(edge.source);
          if (!visitedBack.has(edge.source)) {
            visitedBack.add(edge.source);
            backQueue.push(edge.source);
          }
        }
      }
    }

    return { highlightedNodeIds: nodeIds, highlightedEdgeIds: edgeIds };
  })();

  const functionNodes = built.nodes.map((node) => {
    const matchesFile =
      !activeFileFilter || node.data.sourceFile === activeFileFilter;
    const dimmedBySelection = activeSelectedId
      ? !highlightedNodeIds.has(node.id)
      : false;
    const dimmed = activeSelectedId
      ? dimmedBySelection
      : Boolean(node.data.dimmed || !matchesFile);

    return {
      ...node,
      zIndex: 2,
      selected: node.id === activeSelectedId,
      data: {
        ...node.data,
        onActivePath: activeSelectedId
          ? highlightedNodeIds.has(node.id)
          : false,
        dimmed,
      },
    };
  });

  // Subtle backdrop file-cluster frames behind function nodes.
  const groupNodes: FileGroupFlowNode[] =
    viewMode === "full" && showFileGroups
      ? built.fileGroups.map((fg) => ({
          id: fg.id,
          type: "fileGroup",
          position: { x: fg.x, y: fg.y },
          selectable: false,
          draggable: false,
          focusable: false,
          zIndex: 0,
          style: { pointerEvents: "none" },
          data: {
            file: fg.file,
            nodeCount: fg.nodeCount,
            changedCount: fg.changedCount,
            width: fg.width,
            height: fg.height,
            dimmed: Boolean(
              activeSelectedId ||
                (activeFileFilter && activeFileFilter !== fg.file),
            ),
          },
        }))
      : [];

  const flowNodes: Node[] = [...groupNodes, ...functionNodes];

  const edgesWithHighlight = built.edges.map((edge) => {
    const isHit = activeSelectedId ? highlightedEdgeIds.has(edge.id) : false;
    const dimmed = activeSelectedId ? !isHit : false;
    return {
      ...edge,
      className: isHit ? "cl-edge-animated" : undefined,
      data: {
        ...edge.data,
        showLabel: showEdgeLabels,
      },
      style: {
        ...edge.style,
        opacity: dimmed ? 0.1 : isHit ? 1 : 0.78,
        strokeWidth: isHit ? 2.6 : edge.style?.strokeWidth ?? 1.5,
      },
    };
  });

  const handleNodeClick: NodeMouseHandler = (_, node) => {
    if (node.type === "fileGroup") return;
    setSelectedNodeId(node.id);
    setRightOpen(true);
    const comp = built.components.find((c) => c.nodeIds.includes(node.id));
    if (comp) setActiveComponentId(comp.id);
  };

  const handleResetLayout = () => {
    setSelectedNodeId(null);
    setActiveComponentId(null);
    setActiveFileFilter(null);
    setSearchQuery("");
    setShowChanged(true);
    setShowDirect(true);
    setShowIndirect(true);
    setShowTests(true);
    setShowUnchanged(true);
    setShowUnresolvedOverlay(false);
    setHideIsolated(true);
    setLayoutEpoch((n) => n + 1);
  };

  const modeTabs: {
    id: ExplorerViewMode;
    label: string;
    badge?: string;
    Icon: typeof Network;
  }[] = [
    { id: "impact-paths", label: "Impact Paths", Icon: GitBranch },
    {
      id: "full",
      label: "Full Dependency",
      badge:
        activeResult.resolved_edges && activeResult.resolved_edges.length > 0
          ? activeResult.resolved_edges.length.toLocaleString()
          : undefined,
      Icon: Layers,
    },
    {
      id: "isolated",
      label: "Isolated Nodes",
      badge: isolatedEntries.length.toLocaleString(),
      Icon: Unlink,
    },
    {
      id: "unresolved",
      label: "Unresolved Calls",
      badge: graph_stats.unresolved_call_count.toLocaleString(),
      Icon: AlertTriangle,
    },
  ];

  const isGraphMode = viewMode === "impact-paths" || viewMode === "full";
  const showZeroPathsEmpty =
    viewMode === "impact-paths" &&
    !built.hasAnyResolvedPaths &&
    functionNodes.length === 0;

  return (
    <div className="space-y-4">
      {/* Compact Brand Header */}
      <header className="hero-brand-card rounded-2xl px-5 py-4">
        <div className="relative z-10 flex flex-col gap-2.5 lg:flex-row lg:items-center lg:justify-between">
          <div className="space-y-0.5">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-xl font-bold tracking-tight text-white">
                Dependency Explorer
              </h2>
              <span className="rounded-full border border-white/25 bg-white/12 px-2.5 py-0.5 font-mono text-[10.5px] font-medium text-cyan-100">
                {viewMode === "full" && built.usesFullResolvedEdges
                  ? `${built.components.length} components · ${built.resolvedEdgeCount} edges`
                  : "Verified impact subgraph"}
              </span>
            </div>
            <p className="font-mono text-[11px] text-indigo-100/90">
              {activeResult.metadata.repo_path}{" "}
              <span className="text-white/40">·</span>{" "}
              <span className="text-cyan-200">
                {activeResult.metadata.base_ref}
              </span>{" "}
              →{" "}
              <span className="text-violet-200">
                {activeResult.metadata.target_ref}
              </span>
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Link
              to="/risk"
              className="inline-flex items-center rounded-xl border border-white/25 bg-white/12 px-3 py-1.5 text-xs font-semibold text-white backdrop-blur-xs transition-colors hover:bg-white/20"
            >
              Risk Report
            </Link>
            <Link
              to="/results"
              className="inline-flex items-center rounded-xl bg-white px-3 py-1.5 text-xs font-semibold text-indigo-900 shadow-xs transition-transform hover:-translate-y-0.5"
            >
              Back to Results
            </Link>
          </div>
        </div>
      </header>

      {/* Analysis coverage notice (hidden when Complete) */}
      <AnalysisCoverageBanner
        coverage={activeResult.analysis_coverage}
        compact
      />

      {/* Metrics Strip */}
      <ImpactMetricsBar
        changedCount={built.validTargetCount}
        totalChangedFunctions={activeResult.metadata.total_changed_functions}
        directCount={activeResult.directly_impacted.length}
        indirectCount={activeResult.indirectly_impacted.length}
        unresolvedCount={graph_stats.unresolved_call_count}
        onSelectUnresolved={() => switchMode("unresolved")}
        onSelectChanged={() =>
          switchMode(isolatedEntries.length > 0 ? "isolated" : "full")
        }
      />

      {/* Mode Switcher + Graph Toolbar */}
      <div className="surface-card space-y-2.5 rounded-2xl p-3">
        <div className="flex flex-col gap-2.5 xl:flex-row xl:items-center xl:justify-between">
          {/* 4 Modes */}
          <div
            role="tablist"
            aria-label="Explorer visualization mode"
            className="inline-flex flex-wrap gap-1 rounded-xl border border-border-subtle bg-canvas/85 p-1"
          >
            {modeTabs.map(({ id, label, badge, Icon }) => {
              const active = viewMode === id;
              return (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  onClick={() => switchMode(id)}
                  className={cn(
                    "inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-semibold transition-all",
                    active
                      ? id === "unresolved"
                        ? "bg-amber-500 text-white shadow-xs"
                        : id === "isolated"
                          ? "bg-gradient-to-r from-teal-600 to-cyan-600 text-white shadow-xs"
                          : "bg-gradient-to-r from-indigo-700 to-violet-600 text-white shadow-xs"
                      : "text-ink-muted hover:bg-indigo-50/70 hover:text-indigo-900",
                  )}
                >
                  <Icon className="h-3.5 w-3.5" />
                  <span>{label}</span>
                  {badge && (
                    <span
                      className={cn(
                        "rounded px-1.5 py-0.5 font-mono text-[10px]",
                        active ? "bg-white/20 text-white" : "bg-canvas text-ink-muted",
                      )}
                    >
                      {badge}
                    </span>
                  )}
                </button>
              );
            })}
          </div>

          {/* Complete Graph Controls */}
          {isGraphMode && (
            <div className="flex flex-wrap items-center gap-1.5">
              {!leftOpen && (
                <div className="relative min-w-[160px] sm:w-44">
                  <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
                  <input
                    type="search"
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    placeholder="Search…"
                    aria-label="Search functions or files"
                    className="w-full rounded-lg border border-border-subtle bg-canvas/85 py-1.5 pl-8 pr-2 text-xs text-ink placeholder:text-ink-subtle focus:border-cyan-accent/55 focus:outline-none"
                  />
                </div>
              )}

              {/* Left panel toggle */}
              <button
                type="button"
                aria-pressed={leftOpen}
                onClick={() => setLeftOpen((v) => !v)}
                title="Toggle Navigator panel"
                aria-label="Toggle Navigator panel"
                className={cn(
                  "rounded-lg border p-1.5 transition-colors",
                  leftOpen
                    ? "border-cyan-accent/45 bg-cyan-accent/12 text-sky-800"
                    : "border-border-subtle bg-canvas/80 text-ink-muted hover:text-ink",
                )}
              >
                <PanelLeft className="h-3.5 w-3.5" />
              </button>

              {/* Zoom / Fit / Focus / Reset group */}
              <div className="inline-flex items-center overflow-hidden rounded-lg border border-border-subtle bg-canvas/80">
                <button
                  type="button"
                  onClick={() => void zoomOut({ duration: 180 })}
                  title="Zoom out"
                  aria-label="Zoom out"
                  className="p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-ink"
                >
                  <ZoomOut className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => void zoomIn({ duration: 180 })}
                  title="Zoom in"
                  aria-label="Zoom in"
                  className="border-l border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-ink"
                >
                  <ZoomIn className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => void fitView({ padding: 0.14, duration: 220 })}
                  title="Fit to screen"
                  aria-label="Fit to screen"
                  className="border-l border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-ink"
                >
                  <Scan className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={handleFitSelectedComponent}
                  disabled={built.components.length === 0}
                  title="Fit selected component"
                  aria-label="Fit selected component"
                  className="border-l border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-sky-800 disabled:opacity-40"
                >
                  <Target className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => selectedNodeId && focusNode(selectedNodeId)}
                  disabled={!selectedNodeId}
                  title="Focus selected node"
                  aria-label="Focus selected node"
                  className="border-l border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-sky-800 disabled:opacity-40"
                >
                  <Crosshair className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={handleResetLayout}
                  title="Reset layout"
                  aria-label="Reset layout"
                  className="border-l border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-ink"
                >
                  <RotateCcw className="h-3.5 w-3.5" />
                </button>
              </div>

              {/* View toggles */}
              <div className="inline-flex items-center overflow-hidden rounded-lg border border-border-subtle bg-canvas/80">
                <button
                  type="button"
                  aria-pressed={showMinimap}
                  onClick={() => setShowMinimap((v) => !v)}
                  title="Toggle minimap"
                  aria-label="Toggle minimap"
                  className={cn(
                    "p-1.5 transition-colors",
                    showMinimap
                      ? "bg-surface-elevated text-sky-800"
                      : "text-ink-muted hover:text-ink",
                  )}
                >
                  <MapIcon className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  aria-pressed={showEdgeLabels}
                  onClick={() => setShowEdgeLabels((v) => !v)}
                  title="Toggle edge labels"
                  aria-label="Toggle edge labels"
                  className={cn(
                    "border-l border-border-subtle p-1.5 transition-colors",
                    showEdgeLabels
                      ? "bg-surface-elevated text-sky-800"
                      : "text-ink-muted hover:text-ink",
                  )}
                >
                  <Tag className="h-3.5 w-3.5" />
                </button>
                {viewMode === "full" && (
                  <button
                    type="button"
                    aria-pressed={showFileGroups}
                    onClick={() => setShowFileGroups((v) => !v)}
                    title="Toggle file clusters"
                    aria-label="Toggle file clusters"
                    className={cn(
                      "border-l border-border-subtle p-1.5 transition-colors",
                      showFileGroups
                        ? "bg-surface-elevated text-sky-800"
                        : "text-ink-muted hover:text-ink",
                    )}
                  >
                    <FolderKanban className="h-3.5 w-3.5" />
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => setIsFullscreen((v) => !v)}
                  title={isFullscreen ? "Exit fullscreen" : "Fullscreen graph"}
                  aria-label={
                    isFullscreen ? "Exit fullscreen" : "Fullscreen graph"
                  }
                  className="border-l border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-ink"
                >
                  {isFullscreen ? (
                    <Minimize2 className="h-3.5 w-3.5" />
                  ) : (
                    <Maximize2 className="h-3.5 w-3.5" />
                  )}
                </button>
              </div>

              {/* Right inspector toggle */}
              <button
                type="button"
                aria-pressed={rightOpen}
                onClick={() => setRightOpen((v) => !v)}
                title="Toggle Node Inspector"
                aria-label="Toggle Node Inspector"
                className={cn(
                  "rounded-lg border p-1.5 transition-colors",
                  rightOpen
                    ? "border-cyan-accent/45 bg-cyan-accent/12 text-sky-800"
                    : "border-border-subtle bg-canvas/80 text-ink-muted hover:text-ink",
                )}
              >
                <PanelRight className="h-3.5 w-3.5" />
              </button>
            </div>
          )}
        </div>

        {/* Category Filters */}
        {isGraphMode && (
          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle/70 pt-2">
            <div className="flex flex-wrap items-center gap-1.5">
              {(
                [
                  [
                    "Changed",
                    showChanged,
                    () => setShowChanged((v) => !v),
                    "border-cyan-accent/50 bg-cyan-accent/12 text-sky-900",
                  ],
                  [
                    "Direct",
                    showDirect,
                    () => setShowDirect((v) => !v),
                    "border-orange-accent/50 bg-orange-accent/12 text-orange-900",
                  ],
                  [
                    "Indirect",
                    showIndirect,
                    () => setShowIndirect((v) => !v),
                    "border-violet-accent/50 bg-violet-accent/15 text-indigo-900",
                  ],
                  ...(viewMode === "full"
                    ? ([
                        [
                          "Tests",
                          showTests,
                          () => setShowTests((v) => !v),
                          "border-blue-accent/45 bg-blue-accent/12 text-blue-900",
                        ],
                        [
                          "Unchanged",
                          showUnchanged,
                          () => setShowUnchanged((v) => !v),
                          "border-border-strong bg-surface-elevated text-ink",
                        ],
                      ] as [string, boolean, () => void, string][])
                    : []),
                  [
                    "Unresolved overlay",
                    showUnresolvedOverlay,
                    () => setShowUnresolvedOverlay((v) => !v),
                    "border-amber-accent/50 bg-amber-accent/12 text-amber-900",
                  ],
                ] as [string, boolean, () => void, string][]
              ).map(([label, active, toggle, activeClass]) => (
                <button
                  key={label}
                  type="button"
                  aria-pressed={active}
                  onClick={toggle}
                  className={cn(
                    "rounded-md border px-2 py-1 text-[11px] font-medium transition-colors",
                    active
                      ? activeClass
                      : "border-border-subtle bg-canvas/50 text-ink-muted hover:text-ink",
                  )}
                >
                  {label}
                </button>
              ))}

              {built.isolatedNodeCount > 0 && (
                <button
                  type="button"
                  aria-pressed={hideIsolated}
                  onClick={() => setHideIsolated((v) => !v)}
                  className={cn(
                    "inline-flex items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium transition-colors",
                    hideIsolated
                      ? "border-emerald-accent/40 bg-emerald-accent/12 text-emerald-900"
                      : "border-border-subtle bg-canvas/50 text-ink-muted hover:text-ink",
                  )}
                >
                  {hideIsolated ? (
                    <>
                      <EyeOff className="h-3 w-3" />
                      <span>Show isolated ({built.isolatedNodeCount})</span>
                    </>
                  ) : (
                    <>
                      <Eye className="h-3 w-3" />
                      <span>Hide isolated ({built.isolatedNodeCount})</span>
                    </>
                  )}
                </button>
              )}
            </div>

            <div className="font-mono text-[10px] text-ink-subtle">
              {functionNodes.length} nodes · {built.resolvedEdgeCount} resolved
              edges
              {built.unresolvedEdgeCount > 0
                ? ` · ${built.unresolvedEdgeCount} unresolved`
                : ""}
            </div>
          </div>
        )}

        {isGraphMode &&
          built.truncatedResolvedEdgeCount &&
          built.truncatedResolvedEdgeCount > 0 && (
            <p className="text-[11px] text-sky-800/90">
              Showing first {MAX_FULL_GRAPH_EDGES} verified resolved edges (
              {built.truncatedResolvedEdgeCount.toLocaleString()} more omitted).
            </p>
          )}
        {isGraphMode && built.truncatedUnresolvedCount > 0 && (
          <p className="text-[11px] text-amber-800/90">
            Overlay capped at {MAX_UNRESOLVED_GRAPH_NODES} unresolved nodes.
            Switch to <strong>Unresolved Calls</strong> to browse all{" "}
            {graph_stats.unresolved_call_count.toLocaleString()}.
          </p>
        )}
      </div>

      {/* Main Content */}
      {viewMode === "unresolved" ? (
        <UnresolvedCallsView
          unresolvedCalls={activeResult.unresolved_calls}
          searchQuery={searchQuery}
          onSearchChange={setSearchQuery}
          onOpenEvidence={openEvidence}
        />
      ) : viewMode === "isolated" ? (
        <IsolatedNodesView
          entries={isolatedEntries}
          searchQuery={searchQuery}
          onSearchChange={setSearchQuery}
          onOpenEvidence={openEvidence}
        />
      ) : (
        /* THREE-REGION WORKSPACE: LEFT Navigator | CENTER Canvas | RIGHT Inspector */
        <div
          className={cn(
            "flex flex-col gap-3 lg:flex-row",
            isFullscreen ? "fixed inset-0 z-50 bg-canvas p-3" : "lg:h-[676px]",
          )}
        >
          {/* LEFT — Collapsible Graph Navigator */}
          {leftOpen && (
            <div className="h-[420px] w-full shrink-0 lg:h-full lg:w-[248px]">
              <GraphSidebar
                nodes={built.nodes}
                components={built.components}
                fileMetas={built.fileMetas}
                searchQuery={searchQuery}
                onSearchChange={setSearchQuery}
                activeComponentId={activeComponentId}
                onSelectComponent={fitComponent}
                onFocusNode={focusNode}
                selectedNodeId={selectedNodeId}
                activeFileFilter={activeFileFilter}
                onSelectFile={setActiveFileFilter}
                onCollapse={() => setLeftOpen(false)}
              />
            </div>
          )}

          {/* CENTER — Main Interactive Canvas */}
          <div className="surface-card flex h-full min-w-0 flex-1 flex-col overflow-hidden rounded-2xl">
            {isFullscreen && (
              <div className="flex items-center justify-between border-b border-border-subtle bg-surface/90 px-4 py-2 text-xs">
                <span className="font-semibold text-ink">
                  Fullscreen Dependency Canvas{" "}
                  <span className="ml-2 font-mono text-[10px] text-ink-subtle">
                    Esc to exit
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() => setIsFullscreen(false)}
                  className="inline-flex items-center gap-1 rounded-lg border border-border-strong bg-canvas px-2.5 py-1 text-xs text-ink hover:border-cyan-accent/50"
                >
                  <Minimize2 className="h-3.5 w-3.5" />
                  Exit
                </button>
              </div>
            )}

            {showZeroPathsEmpty ? (
              <div className="cl-graph-surface flex min-h-[560px] flex-1 flex-col items-center justify-center gap-4 p-8 text-center">
                <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-amber-accent/35 bg-amber-accent/10 text-amber-800">
                  <GitBranch className="h-5 w-5" />
                </div>
                <div className="max-w-lg space-y-2">
                  <h3 className="text-base font-semibold text-ink">
                    No confirmed external impact paths for this diff
                  </h3>
                  <p className="text-xs leading-relaxed text-ink-muted">
                    {isolatedEntries.length > 0 ? (
                      <>
                        All{" "}
                        <strong className="text-sky-800">
                          {isolatedEntries.length} matched changed{" "}
                          {isolatedEntries.length === 1
                            ? "function"
                            : "functions"}
                        </strong>{" "}
                        are tracked as isolated (
                        {[
                          isolatedBreakdown.testCount > 0
                            ? `${isolatedBreakdown.testCount} test`
                            : "",
                          isolatedBreakdown.sameRangeCount > 0
                            ? `${isolatedBreakdown.sameRangeCount} callers also changed`
                            : "",
                          isolatedBreakdown.entryCount > 0
                            ? `${isolatedBreakdown.entryCount} entry point`
                            : "",
                        ]
                          .filter(Boolean)
                          .join(" · ") || "no resolved callers"}
                        ).{" "}
                        {graph_stats.unresolved_call_count > 0 && (
                          <>
                            <strong>
                              {graph_stats.unresolved_call_count.toLocaleString()}{" "}
                              unresolved call(s) were not traversed
                            </strong>
                            .
                          </>
                        )}
                      </>
                    ) : (
                      "This snapshot contains no resolved caller-to-callee dependency chains."
                    )}
                  </p>
                </div>
                <div
                  role="alert"
                  className="sr-only"
                >
                  No resolved dependency paths exist in this analysis.{" "}
                  {graph_stats.unresolved_call_count.toLocaleString()} unresolved
                  call(s) were not traversed and no dependency edges have been
                  invented.
                </div>
                <div className="flex flex-wrap items-center justify-center gap-2">
                  {activeResult.resolved_edges &&
                    activeResult.resolved_edges.length > 0 && (
                      <button
                        type="button"
                        onClick={() => switchMode("full")}
                        className="rounded-xl border border-violet-accent/50 bg-violet-accent/15 px-3.5 py-2 text-xs font-medium text-indigo-900 hover:bg-violet-accent/25"
                      >
                        Open Full Dependency ({activeResult.resolved_edges.length} edges)
                      </button>
                    )}
                  {isolatedEntries.length > 0 && (
                    <button
                      type="button"
                      onClick={() => switchMode("isolated")}
                      className="rounded-xl border border-cyan-accent/45 bg-cyan-accent/15 px-3.5 py-2 text-xs font-medium text-sky-900 hover:bg-cyan-accent/25"
                    >
                      Inspect {isolatedEntries.length} Isolated Functions
                    </button>
                  )}
                  {graph_stats.unresolved_call_count > 0 && (
                    <button
                      type="button"
                      onClick={() => switchMode("unresolved")}
                      className="rounded-xl border border-amber-accent/45 bg-amber-accent/15 px-3.5 py-2 text-xs font-medium text-amber-900 hover:bg-amber-accent/25"
                    >
                      Browse {graph_stats.unresolved_call_count.toLocaleString()} Unresolved
                    </button>
                  )}
                </div>
              </div>
            ) : functionNodes.length === 0 ? (
              <div className="cl-graph-surface flex min-h-[560px] flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
                <Info className="h-7 w-7 text-ink-subtle" />
                <p className="text-sm font-medium text-ink">
                  No graph nodes match the active filters
                </p>
                <button
                  type="button"
                  onClick={handleResetLayout}
                  className="rounded-xl border border-border-strong bg-surface-elevated px-3.5 py-2 text-xs font-medium text-ink-secondary hover:text-ink"
                >
                  Reset Filters
                </button>
              </div>
            ) : (
              <div
                className={cn(
                  "cl-graph-surface relative w-full",
                  isFullscreen
                    ? "min-h-[420px] flex-1"
                    : "h-[620px] min-h-[520px]",
                )}
              >
                <ReactFlow
                  key={`${viewMode}-${layoutEpoch}`}
                  style={{ width: "100%", height: "100%" }}
                  nodes={flowNodes}
                  edges={edgesWithHighlight}
                  nodeTypes={nodeTypes}
                  edgeTypes={edgeTypes}
                  onNodeClick={handleNodeClick}
                  onPaneClick={() => setSelectedNodeId(null)}
                  fitView
                  fitViewOptions={{ padding: 0.12 }}
                  minZoom={0.06}
                  maxZoom={2.5}
                  proOptions={{ hideAttribution: true }}
                >
                  <Background
                    variant={BackgroundVariant.Dots}
                    gap={22}
                    size={1}
                    color="rgba(148,163,184,0.14)"
                  />
                  {showMinimap && (
                    <MiniMap
                      pannable
                      zoomable
                      className="hidden sm:block !rounded-xl !border-border-subtle !bg-surface/90"
                      nodeColor={(node) => {
                        if (node.type === "fileGroup") return "transparent";
                        const cat = (node as ChangeLensFlowNode).data.category;
                        if (cat === "changed" || cat === "isolated")
                          return "#22d3ee";
                        if (cat === "direct") return "#f97316";
                        if (cat === "indirect" || cat === "sink")
                          return "#8b5cf6";
                        if (cat === "entry") return "#10b981";
                        if (cat === "test") return "#3b82f6";
                        if (cat === "unresolved") return "#f59e0b";
                        return "#64748b";
                      }}
                    />
                  )}
                </ReactFlow>
              </div>
            )}

            <GraphLegend direction={built.layoutDirection} />
          </div>

          {/* RIGHT — Collapsible Contextual NodeInspector */}
          {rightOpen && (
            <div className="h-[460px] w-full shrink-0 lg:h-full lg:w-[300px]">
              <NodeInspector
                selectedNode={selectedNode}
                relations={selectedRelations}
                onSelectNode={(id) => setSelectedNodeId(id)}
                onFocusNode={focusNode}
                onClearSelection={() => {
                  setSelectedNodeId(null);
                  setRightOpen(false);
                }}
                onOpenEvidence={openEvidence}
                onJumpToUnresolved={() => switchMode("unresolved")}
                totalUnresolvedCount={graph_stats.unresolved_call_count}
              />
            </div>
          )}
        </div>
      )}

      {/* Key Insights */}
      <ImpactInsights insights={insights} graphStats={graph_stats} />
    </div>
  );
}

export function ExplorerPage() {
  return (
    <ReactFlowProvider>
      <ExplorerCanvas />
    </ReactFlowProvider>
  );
}