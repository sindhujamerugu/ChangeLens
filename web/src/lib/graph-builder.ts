import { MarkerType, type Edge, type Node } from "@xyflow/react";
import {
  runAdaptiveLayout,
  type FileGroupBox,
  type GraphComponentMeta,
  type GraphFileMeta,
} from "@/lib/graph-layout";
import { getSymbolIdentityKey } from "@/lib/utils";
import type {
  AnalyzeApiResponse,
  CallSiteDto,
  MatchedChangedFunctionDto,
  ResolvedEdgeDto,
  SymbolIdDto,
  UnresolvedCallDto,
} from "@/types/api";
import type { SelectedEvidence } from "@/types/evidence";

export type GraphNodeCategory =
  | "changed"
  | "isolated"
  | "direct"
  | "indirect"
  | "entry"
  | "test"
  | "unchanged"
  | "sink"
  | "unresolved"
  | "intermediate";

export type ExplorerViewMode =
  | "impact-paths"
  | "full"
  | "isolated"
  | "unresolved";

export type IsolatedReason =
  | "test-function"
  | "entry-point"
  | "callers-also-changed"
  | "no-crate-roots"
  | "no-resolved-caller";

export interface IsolatedChangedEntry {
  id: string;
  matched: MatchedChangedFunctionDto & { matched_symbol: SymbolIdDto };
  reason: IsolatedReason;
  explanation: string;
  changedCallerCount: number;
  outgoingUnresolvedCount: number;
}

export type UnresolvedCategory =
  | "Method Call (Receiver Unknown)"
  | "Unsupported Binding Scope"
  | "Std / External Qualified"
  | "Internal / Type Qualified"
  | "Closure Body"
  | "Glob / Unresolvable Import"
  | "Prelude / Not Found"
  | "Complex Callee"
  | "Other Conservative";

export interface ChangeLensNodeData extends Record<string, unknown> {
  category: GraphNodeCategory;
  label: string;
  subtitle: string;
  sourceFile: string;
  badge: string;
  symbol?: SymbolIdDto;
  identityKey: string;
  evidence?: SelectedEvidence;
  targetCount?: number;
  hopDistance?: number;
  isChanged?: boolean;
  dimmed?: boolean;
  onActivePath?: boolean;
}

export type ChangeLensFlowNode = Node<ChangeLensNodeData, "functionNode">;

export interface ChangeLensEdgeData extends Record<string, unknown> {
  edgeKind: "resolved" | "multi-target-sink" | "unresolved";
  callSite?: CallSiteDto;
  label?: string;
  showLabel?: boolean;
}

export type ChangeLensFlowEdge = Edge<ChangeLensEdgeData>;

export interface GraphFilterOptions {
  showChanged: boolean;
  showDirect: boolean;
  showIndirect: boolean;
  showUnresolved: boolean;
  showTests?: boolean;
  showUnchanged?: boolean;
  hideIsolated?: boolean;
  emitFileGroups?: boolean;
  searchQuery: string;
}

export interface BuiltGraphResult {
  nodes: ChangeLensFlowNode[];
  edges: ChangeLensFlowEdge[];
  components: GraphComponentMeta[];
  fileGroups: FileGroupBox[];
  fileMetas: GraphFileMeta[];
  bounds: { width: number; height: number };
  layoutDirection: "LR" | "RL";
  validTargetCount: number;
  usesMultiTargetSink: boolean;
  resolvedEdgeCount: number;
  unresolvedEdgeCount: number;
  isolatedNodeCount: number;
  truncatedUnresolvedCount: number;
  hasAnyResolvedPaths: boolean;
  hasGraphData: boolean;
  usesFullResolvedEdges?: boolean;
  truncatedResolvedEdgeCount?: number;
}

export interface NodeRelationEntry {
  node: ChangeLensFlowNode;
  callSite?: CallSiteDto;
  hops: number;
  edgeKind: "resolved" | "multi-target-sink";
}

export interface NodeRelations {
  directCallers: NodeRelationEntry[];
  indirectCallers: NodeRelationEntry[];
  directCallees: NodeRelationEntry[];
  unresolvedFromCaller: UnresolvedCallDto[];
}

export interface ExplorerInsight {
  id: string;
  tone: "cyan" | "orange" | "violet" | "amber" | "slate";
  title: string;
  description: string;
}

export const MULTI_TARGET_SINK_ID = "sink:matched-change-set";
export const MAX_UNRESOLVED_GRAPH_NODES = 60;
export const MAX_FULL_GRAPH_EDGES = 500;

export function makeSymbolNodeId(sym: SymbolIdDto): string {
  return `sym:${getSymbolIdentityKey(sym)}`;
}

export function isValidMatchedTarget(
  m: MatchedChangedFunctionDto,
): m is MatchedChangedFunctionDto & { matched_symbol: SymbolIdDto } {
  return (
    (m.match_status === "Confirmed" || m.match_status === "Probable") &&
    m.matched_symbol !== null
  );
}

export function isTestSymbol(sym: SymbolIdDto): boolean {
  return (
    sym.mod_path.some((seg) => seg === "tests" || seg.endsWith("_tests")) ||
    sym.fn_name.startsWith("test_")
  );
}

export function isEntrySymbol(sym: SymbolIdDto): boolean {
  return sym.fn_name === "main" && sym.mod_path.length === 0;
}

const KNOWN_STD_OR_EXT_PREFIXES = new Set([
  "std",
  "core",
  "alloc",
  "Vec",
  "String",
  "Path",
  "PathBuf",
  "BTreeMap",
  "BTreeSet",
  "HashMap",
  "HashSet",
  "Option",
  "Result",
  "Box",
  "Arc",
  "Rc",
  "RefCell",
  "Cell",
  "Cow",
  "Mutex",
  "RwLock",
  "Duration",
  "SystemTime",
  "Instant",
  "git2",
  "Repository",
  "DiffOptions",
  "tempfile",
  "tree_sitter",
  "tokio",
  "serde",
  "serde_json",
  "axum",
  "anyhow",
  "petgraph",
  "u8",
  "u16",
  "u32",
  "u64",
  "usize",
  "i8",
  "i16",
  "i32",
  "i64",
  "isize",
]);

export function classifyUnresolvedCall(u: UnresolvedCallDto): UnresolvedCategory {
  switch (u.reason) {
    case "ReceiverTypeUnknown":
      return "Method Call (Receiver Unknown)";
    case "UnsupportedBindingForm":
      return "Unsupported Binding Scope";
    case "InsideClosure":
      return "Closure Body";
    case "UnresolvableImport":
    case "AmbiguousImportClassification":
    case "FunctionBodyImport":
    case "DuplicateAlias":
    case "AliasPathTooComplex":
      return "Glob / Unresolvable Import";
    case "ComplexCallee":
      return "Complex Callee";
    case "NotFound":
      return "Prelude / Not Found";
    case "UnanchoredQualifiedPath": {
      const first = u.path_prefix[0] ?? "";
      return KNOWN_STD_OR_EXT_PREFIXES.has(first)
        ? "Std / External Qualified"
        : "Internal / Type Qualified";
    }
    default:
      return "Other Conservative";
  }
}

export function classifyIsolatedChanged(
  response: AnalyzeApiResponse,
): IsolatedChangedEntry[] {
  const resolvedEdges: ResolvedEdgeDto[] = response.resolved_edges ?? [];
  const validTargets = response.matched_changed_functions.filter(
    isValidMatchedTarget,
  );
  const changedIdSet = new Set(
    validTargets.map((m) => makeSymbolNodeId(m.matched_symbol)),
  );
  const impactedIdSet = new Set([
    ...response.directly_impacted.map((i) => makeSymbolNodeId(i.symbol)),
    ...response.indirectly_impacted.map((i) => makeSymbolNodeId(i.symbol)),
  ]);

  const incomingChangedCallers = new Map<string, number>();
  const incomingUnchangedCallers = new Map<string, number>();
  for (const e of resolvedEdges) {
    const callerId = makeSymbolNodeId(e.caller);
    const calleeId = makeSymbolNodeId(e.callee);
    if (changedIdSet.has(callerId)) {
      incomingChangedCallers.set(
        calleeId,
        (incomingChangedCallers.get(calleeId) ?? 0) + 1,
      );
    } else {
      incomingUnchangedCallers.set(
        calleeId,
        (incomingUnchangedCallers.get(calleeId) ?? 0) + 1,
      );
    }
  }

  const unresolvedByCaller = new Map<string, number>();
  for (const u of response.unresolved_calls) {
    const cid = makeSymbolNodeId(u.caller);
    unresolvedByCaller.set(cid, (unresolvedByCaller.get(cid) ?? 0) + 1);
  }

  const noCrates = (response.graph_stats?.crate_root_count ?? 0) === 0;
  const entries: IsolatedChangedEntry[] = [];
  const seen = new Set<string>();

  for (const m of validTargets) {
    const id = makeSymbolNodeId(m.matched_symbol);
    if (seen.has(id)) continue;
    seen.add(id);

    const unchangedCount = incomingUnchangedCallers.get(id) ?? 0;
    if (unchangedCount > 0 && impactedIdSet.size > 0) {
      continue;
    }

    const changedCallerCount = incomingChangedCallers.get(id) ?? 0;
    const outgoingUnresolvedCount = unresolvedByCaller.get(id) ?? 0;
    const sym = m.matched_symbol;

    let reason: IsolatedReason;
    let explanation: string;
    if (noCrates) {
      reason = "no-crate-roots";
      explanation =
        "No Cargo crate root was discovered, so cross-file dependency resolution could not run.";
    } else if (isTestSymbol(sym)) {
      reason = "test-function";
      explanation =
        "Test function inside a test module/name pattern; test functions typically have no production callers.";
    } else if (isEntrySymbol(sym)) {
      reason = "entry-point";
      explanation =
        "Binary entry point (`main`); invoked by the runtime rather than by other functions in this crate.";
    } else if (changedCallerCount > 0) {
      reason = "callers-also-changed";
      explanation = `Has ${changedCallerCount} verified incoming ${changedCallerCount === 1 ? "edge" : "edges"}, all from functions that also changed in this commit range (distance-0 BFS seeds).`;
    } else {
      reason = "no-resolved-caller";
      explanation =
        "No unchanged or changed function in the target snapshot resolved a static call to this function.";
    }

    entries.push({
      id,
      matched: m,
      reason,
      explanation,
      changedCallerCount,
      outgoingUnresolvedCount,
    });
  }

  return entries.sort((a, b) => a.id.localeCompare(b.id));
}

function formatCallSiteLabel(cs: CallSiteDto): string {
  return `${cs.file}:${cs.start_line}:${cs.start_col}`;
}

function appendUnresolvedOverlay(
  response: AnalyzeApiResponse,
  nodeMap: Map<string, ChangeLensFlowNode>,
  edgeMap: Map<string, ChangeLensFlowEdge>,
  makeCallerFallback: (sym: SymbolIdDto) => ChangeLensFlowNode,
): number {
  if (response.unresolved_calls.length === 0) return 0;
  const sortedUnres = [...response.unresolved_calls].sort((a, b) => {
    const ka = `${getSymbolIdentityKey(a.caller)}:${a.call_site.file}:${a.call_site.start_line}:${a.call_site.start_col}:${a.callee_name}`;
    const kb = `${getSymbolIdentityKey(b.caller)}:${b.call_site.file}:${b.call_site.start_line}:${b.call_site.start_col}:${b.callee_name}`;
    return ka.localeCompare(kb);
  });
  const slice = sortedUnres.slice(0, MAX_UNRESOLVED_GRAPH_NODES);
  const truncated = Math.max(0, sortedUnres.length - slice.length);

  slice.forEach((u, idx) => {
    const callerId = makeSymbolNodeId(u.caller);
    if (!nodeMap.has(callerId)) {
      nodeMap.set(callerId, makeCallerFallback(u.caller));
    }
    const targetText =
      u.path_prefix.length > 0
        ? `${u.path_prefix.join("::")}::${u.callee_name}`
        : u.callee_name || "(complex)";
    const unresId = `unresolved:${idx}:${callerId}:${u.call_site.start_line}:${u.call_site.start_col}:${targetText}`;

    nodeMap.set(unresId, {
      id: unresId,
      type: "functionNode",
      position: { x: 0, y: 0 },
      data: {
        category: "unresolved",
        label: targetText,
        subtitle: formatCallSiteLabel(u.call_site),
        sourceFile: u.call_site.file,
        badge: u.reason,
        identityKey: unresId,
        evidence: { kind: "unresolved", item: u },
      },
    });
    edgeMap.set(`e:unres:${callerId}->${unresId}`, {
      id: `e:unres:${callerId}->${unresId}`,
      source: callerId,
      target: unresId,
      type: "dependencyEdge",
      animated: false,
      markerEnd: {
        type: MarkerType.ArrowClosed,
        width: 13,
        height: 13,
        color: "#f59e0b",
      },
      data: {
        edgeKind: "unresolved",
        callSite: u.call_site,
        label: "unresolved · not traversed",
      },
      style: {
        stroke: "#f59e0b",
        strokeWidth: 1.4,
        strokeDasharray: "4 4",
      },
    });
  });

  return truncated;
}

/**
 * Full Dependency Graph strictly backed by verified `resolved_edges`.
 * Uses natural left-to-right `LR` caller → callee direction with adaptive
 * component packing, rank wrapping, and subtle file-cluster frames.
 */
export function buildFullDependencyGraph(
  response: AnalyzeApiResponse,
  filters: GraphFilterOptions,
): BuiltGraphResult {
  if (
    !response.graph_stats ||
    !response.resolved_edges ||
    response.resolved_edges.length === 0
  ) {
    return buildImpactGraph(response, filters);
  }

  const validTargetMap = new Map<
    string,
    MatchedChangedFunctionDto & { matched_symbol: SymbolIdDto }
  >();
  for (const m of response.matched_changed_functions) {
    if (isValidMatchedTarget(m)) {
      const id = makeSymbolNodeId(m.matched_symbol);
      if (!validTargetMap.has(id)) validTargetMap.set(id, m);
    }
  }
  const directMap = new Map(
    response.directly_impacted.map((i) => [makeSymbolNodeId(i.symbol), i]),
  );
  const indirectMap = new Map(
    response.indirectly_impacted.map((i) => [makeSymbolNodeId(i.symbol), i]),
  );

  // Determine degree across resolved edges so isolated changed functions receive the distinct `isolated` treatment.
  const degreeIds = new Set<string>();
  for (const e of response.resolved_edges) {
    degreeIds.add(makeSymbolNodeId(e.caller));
    degreeIds.add(makeSymbolNodeId(e.callee));
  }

  const makeNodeForSymbol = (sym: SymbolIdDto): ChangeLensFlowNode => {
    const id = makeSymbolNodeId(sym);
    const isChanged = validTargetMap.has(id);
    const direct = directMap.get(id);
    if (direct) {
      return {
        id,
        type: "functionNode",
        position: { x: 0, y: 0 },
        data: {
          category: "direct",
          label: sym.fn_name,
          subtitle: sym.display,
          sourceFile: sym.file,
          badge: "Direct · 1 hop",
          symbol: sym,
          identityKey: getSymbolIdentityKey(sym),
          hopDistance: 1,
          isChanged: false,
          evidence: { kind: "impacted", item: direct, relationship: "direct" },
        },
      };
    }
    const indirect = indirectMap.get(id);
    if (indirect) {
      return {
        id,
        type: "functionNode",
        position: { x: 0, y: 0 },
        data: {
          category: "indirect",
          label: sym.fn_name,
          subtitle: sym.display,
          sourceFile: sym.file,
          badge: `Indirect · ${indirect.hop_distance}h`,
          symbol: sym,
          identityKey: getSymbolIdentityKey(sym),
          hopDistance: indirect.hop_distance,
          isChanged: false,
          evidence: {
            kind: "impacted",
            item: indirect,
            relationship: "indirect",
          },
        },
      };
    }
    const changed = validTargetMap.get(id);
    if (changed) {
      const cat: GraphNodeCategory = isEntrySymbol(sym)
        ? "entry"
        : isTestSymbol(sym)
          ? "test"
          : !degreeIds.has(id)
            ? "isolated"
            : "changed";
      return {
        id,
        type: "functionNode",
        position: { x: 0, y: 0 },
        data: {
          category: cat,
          label: sym.fn_name,
          subtitle: sym.display,
          sourceFile: sym.file,
          badge:
            cat === "entry"
              ? "Entry · chg"
              : cat === "test"
                ? "Test · chg"
                : cat === "isolated"
                  ? "Isolated"
                  : changed.match_status,
          symbol: sym,
          identityKey: getSymbolIdentityKey(sym),
          hopDistance: 0,
          isChanged: true,
          evidence: { kind: "matched", item: changed },
        },
      };
    }
    const cat: GraphNodeCategory = isEntrySymbol(sym)
      ? "entry"
      : isTestSymbol(sym)
        ? "test"
        : "unchanged";
    return {
      id,
      type: "functionNode",
      position: { x: 0, y: 0 },
      data: {
        category: cat,
        label: sym.fn_name,
        subtitle: sym.display,
        sourceFile: sym.file,
        badge:
          cat === "entry"
            ? "Entry"
            : cat === "test"
              ? "Test"
              : isChanged
                ? "Changed"
                : "Dependency",
        symbol: sym,
        identityKey: getSymbolIdentityKey(sym),
        isChanged,
      },
    };
  };

  const nodeMap = new Map<string, ChangeLensFlowNode>();
  const edgeMap = new Map<string, ChangeLensFlowEdge>();

  for (const [, m] of validTargetMap) {
    const id = makeSymbolNodeId(m.matched_symbol);
    nodeMap.set(id, makeNodeForSymbol(m.matched_symbol));
  }

  const sortedEdges = [...response.resolved_edges].sort((a, b) => {
    const aRel =
      validTargetMap.has(makeSymbolNodeId(a.caller)) ||
      validTargetMap.has(makeSymbolNodeId(a.callee))
        ? 0
        : 1;
    const bRel =
      validTargetMap.has(makeSymbolNodeId(b.caller)) ||
      validTargetMap.has(makeSymbolNodeId(b.callee))
        ? 0
        : 1;
    if (aRel !== bRel) return aRel - bRel;
    const ka = `${makeSymbolNodeId(a.caller)}->${makeSymbolNodeId(a.callee)}:${a.call_site.start_line}:${a.call_site.start_col}`;
    const kb = `${makeSymbolNodeId(b.caller)}->${makeSymbolNodeId(b.callee)}:${b.call_site.start_line}:${b.call_site.start_col}`;
    return ka.localeCompare(kb);
  });

  const edgeSlice = sortedEdges.slice(0, MAX_FULL_GRAPH_EDGES);
  const truncatedResolvedEdgeCount = Math.max(
    0,
    sortedEdges.length - edgeSlice.length,
  );

  for (const e of edgeSlice) {
    const callerId = makeSymbolNodeId(e.caller);
    const calleeId = makeSymbolNodeId(e.callee);
    if (!nodeMap.has(callerId)) {
      nodeMap.set(callerId, makeNodeForSymbol(e.caller));
    }
    if (!nodeMap.has(calleeId)) {
      nodeMap.set(calleeId, makeNodeForSymbol(e.callee));
    }
    const edgeId = `e:full:${callerId}->${calleeId}:${e.call_site.file}:${e.call_site.start_line}:${e.call_site.start_col}`;
    if (!edgeMap.has(edgeId)) {
      const targetIsChanged = validTargetMap.has(calleeId);
      edgeMap.set(edgeId, {
        id: edgeId,
        source: callerId,
        target: calleeId,
        type: "dependencyEdge",
        animated: false,
        markerEnd: {
          type: MarkerType.ArrowClosed,
          width: 14,
          height: 14,
          color: targetIsChanged ? "#22d3ee" : "#64748b",
        },
        data: {
          edgeKind: "resolved",
          callSite: e.call_site,
          label: formatCallSiteLabel(e.call_site),
        },
        style: {
          stroke: targetIsChanged ? "#22d3ee" : "#64748b",
          strokeWidth: targetIsChanged ? 1.85 : 1.35,
        },
      });
    }
  }

  const truncatedUnresolvedCount = filters.showUnresolved
    ? appendUnresolvedOverlay(response, nodeMap, edgeMap, makeNodeForSymbol)
    : 0;

  const allowed = new Set<GraphNodeCategory>(["entry"]);
  if (filters.showChanged) {
    allowed.add("changed");
    allowed.add("isolated");
  }
  if (filters.showDirect) allowed.add("direct");
  if (filters.showIndirect) allowed.add("indirect");
  if (filters.showTests !== false) allowed.add("test");
  if (filters.showUnchanged !== false) {
    allowed.add("unchanged");
    allowed.add("intermediate");
  }
  if (filters.showUnresolved) allowed.add("unresolved");

  const q = filters.searchQuery.trim().toLowerCase();
  const visibleNodes = Array.from(nodeMap.values())
    .filter((n) => allowed.has(n.data.category))
    .sort((a, b) => a.id.localeCompare(b.id))
    .map((n) => {
      if (!q) return n;
      const hay =
        `${n.data.label} ${n.data.subtitle} ${n.data.sourceFile} ${n.data.badge}`.toLowerCase();
      return { ...n, data: { ...n.data, dimmed: !hay.includes(q) } };
    });

  const visIds = new Set(visibleNodes.map((n) => n.id));
  const visibleEdges = Array.from(edgeMap.values())
    .filter((e) => visIds.has(e.source) && visIds.has(e.target))
    .sort((a, b) => a.id.localeCompare(b.id));

  const connectedIds = new Set<string>();
  for (const e of visibleEdges) {
    connectedIds.add(e.source);
    connectedIds.add(e.target);
  }
  const isolatedNodeCount = visibleNodes.filter(
    (n) => !connectedIds.has(n.id),
  ).length;
  const finalNodes = filters.hideIsolated
    ? visibleNodes.filter((n) => connectedIds.has(n.id))
    : visibleNodes;

  const layout = runAdaptiveLayout(finalNodes, visibleEdges, {
    direction: "LR",
    maxRankRows: 6,
    emitFileGroups: filters.emitFileGroups ?? true,
    isChangedNode: (n) => Boolean((n as ChangeLensFlowNode).data.isChanged),
    getNodeFile: (n) => (n as ChangeLensFlowNode).data.sourceFile,
    getNodeLabel: (n) => (n as ChangeLensFlowNode).data.label,
  });

  return {
    nodes: layout.nodes,
    edges: visibleEdges,
    components: layout.components,
    fileGroups: layout.fileGroups,
    fileMetas: layout.fileMetas,
    bounds: layout.bounds,
    layoutDirection: "LR",
    validTargetCount: validTargetMap.size,
    usesMultiTargetSink: false,
    resolvedEdgeCount: visibleEdges.filter(
      (e) => e.data?.edgeKind !== "unresolved",
    ).length,
    unresolvedEdgeCount: visibleEdges.filter(
      (e) => e.data?.edgeKind === "unresolved",
    ).length,
    isolatedNodeCount,
    truncatedUnresolvedCount,
    hasAnyResolvedPaths:
      response.directly_impacted.length > 0 ||
      response.indirectly_impacted.length > 0,
    hasGraphData: true,
    usesFullResolvedEdges: true,
    truncatedResolvedEdgeCount,
  };
}

/**
 * Build the Impact Paths subgraph strictly from returned impact paths.
 * Uses `RL` visual direction so reading left-to-right shows
 * `Changed / Sink → Direct (1 hop) → Indirect (2+ hops)` while arrows strictly
 * preserve `edge.source = caller` → `edge.target = callee`.
 */
export function buildImpactGraph(
  response: AnalyzeApiResponse,
  filters: GraphFilterOptions,
): BuiltGraphResult {
  if (!response.graph_stats) {
    return {
      nodes: [],
      edges: [],
      components: [],
      fileGroups: [],
      fileMetas: [],
      bounds: { width: 0, height: 0 },
      layoutDirection: "RL",
      validTargetCount: 0,
      usesMultiTargetSink: false,
      resolvedEdgeCount: 0,
      unresolvedEdgeCount: 0,
      isolatedNodeCount: 0,
      truncatedUnresolvedCount: 0,
      hasAnyResolvedPaths: false,
      hasGraphData: false,
    };
  }

  const validTargetMap = new Map<
    string,
    MatchedChangedFunctionDto & { matched_symbol: SymbolIdDto }
  >();
  for (const m of response.matched_changed_functions) {
    if (isValidMatchedTarget(m)) {
      const id = makeSymbolNodeId(m.matched_symbol);
      if (!validTargetMap.has(id)) validTargetMap.set(id, m);
    }
  }
  const validTargetIds = Array.from(validTargetMap.keys()).sort();
  const validTargetCount = validTargetIds.length;
  const usesMultiTargetSink = validTargetCount > 1;
  const singleTargetId = validTargetCount === 1 ? validTargetIds[0] : null;
  const finalSinkId = usesMultiTargetSink
    ? MULTI_TARGET_SINK_ID
    : singleTargetId;

  const nodeMap = new Map<string, ChangeLensFlowNode>();
  const edgeMap = new Map<string, ChangeLensFlowEdge>();

  const ensureNode = (
    id: string,
    factory: () => ChangeLensFlowNode,
  ): ChangeLensFlowNode => {
    const existing = nodeMap.get(id);
    if (existing) return existing;
    const created = factory();
    nodeMap.set(id, created);
    return created;
  };

  for (const id of validTargetIds) {
    const m = validTargetMap.get(id)!;
    const sym = m.matched_symbol;
    ensureNode(id, () => ({
      id,
      type: "functionNode",
      position: { x: 0, y: 0 },
      data: {
        category: "changed",
        label: sym.fn_name,
        subtitle: sym.display,
        sourceFile: sym.file,
        badge: m.match_status,
        symbol: sym,
        identityKey: getSymbolIdentityKey(sym),
        hopDistance: 0,
        isChanged: true,
        evidence: { kind: "matched", item: m },
      },
    }));
  }

  const allImpacted = [
    ...response.directly_impacted.map((item) => ({
      item,
      relationship: "direct" as const,
    })),
    ...response.indirectly_impacted.map((item) => ({
      item,
      relationship: "indirect" as const,
    })),
  ].sort((a, b) =>
    getSymbolIdentityKey(a.item.symbol).localeCompare(
      getSymbolIdentityKey(b.item.symbol),
    ),
  );

  let usesSinkEdge = false;

  for (const { item, relationship } of allImpacted) {
    const impNodeId = makeSymbolNodeId(item.symbol);
    nodeMap.set(impNodeId, {
      id: impNodeId,
      type: "functionNode",
      position: { x: 0, y: 0 },
      data: {
        category: relationship,
        label: item.symbol.fn_name,
        subtitle: item.symbol.display,
        sourceFile: item.symbol.file,
        badge:
          relationship === "direct"
            ? "Direct · 1 hop"
            : `Indirect · ${item.hop_distance}h`,
        symbol: item.symbol,
        identityKey: getSymbolIdentityKey(item.symbol),
        hopDistance: item.hop_distance,
        isChanged: false,
        evidence: { kind: "impacted", item, relationship },
      },
    });

    const steps = item.path_to_changed;
    for (let i = 0; i < steps.length; i += 1) {
      const step = steps[i];
      const callerId = makeSymbolNodeId(step.caller);
      ensureNode(callerId, () => ({
        id: callerId,
        type: "functionNode",
        position: { x: 0, y: 0 },
        data: {
          category: "intermediate",
          label: step.caller.fn_name,
          subtitle: step.caller.display,
          sourceFile: step.caller.file,
          badge: "Path step",
          symbol: step.caller,
          identityKey: getSymbolIdentityKey(step.caller),
        },
      }));

      if (i < steps.length - 1) {
        const nextCaller = steps[i + 1].caller;
        const calleeId = makeSymbolNodeId(nextCaller);
        ensureNode(calleeId, () => ({
          id: calleeId,
          type: "functionNode",
          position: { x: 0, y: 0 },
          data: {
            category: "intermediate",
            label: nextCaller.fn_name,
            subtitle: nextCaller.display,
            sourceFile: nextCaller.file,
            badge: "Path step",
            symbol: nextCaller,
            identityKey: getSymbolIdentityKey(nextCaller),
          },
        }));

        const edgeId = `e:res:${callerId}->${calleeId}:${step.call_site.file}:${step.call_site.start_line}:${step.call_site.start_col}`;
        if (!edgeMap.has(edgeId)) {
          edgeMap.set(edgeId, {
            id: edgeId,
            source: callerId,
            target: calleeId,
            type: "dependencyEdge",
            animated: false,
            markerEnd: {
              type: MarkerType.ArrowClosed,
              width: 15,
              height: 15,
              color: "#a78bfa",
            },
            data: {
              edgeKind: "resolved",
              callSite: step.call_site,
              label: formatCallSiteLabel(step.call_site),
            },
            style: { stroke: "#a78bfa", strokeWidth: 2 },
          });
        }
      } else if (finalSinkId) {
        if (usesMultiTargetSink) {
          usesSinkEdge = true;
          ensureNode(MULTI_TARGET_SINK_ID, () => ({
            id: MULTI_TARGET_SINK_ID,
            type: "functionNode",
            position: { x: 0, y: 0 },
            data: {
              category: "sink",
              label: `Matched Change Set (${validTargetCount})`,
              subtitle: "Exact target omitted by API; no edge guessed",
              sourceFile: `${validTargetCount} matched targets`,
              badge: `${validTargetCount} targets`,
              identityKey: MULTI_TARGET_SINK_ID,
              hopDistance: 0,
              targetCount: validTargetCount,
            },
          }));
        }

        const edgeId = `e:end:${callerId}->${finalSinkId}:${step.call_site.file}:${step.call_site.start_line}:${step.call_site.start_col}`;
        if (!edgeMap.has(edgeId)) {
          edgeMap.set(edgeId, {
            id: edgeId,
            source: callerId,
            target: finalSinkId,
            type: "dependencyEdge",
            animated: false,
            markerEnd: {
              type: MarkerType.ArrowClosed,
              width: 15,
              height: 15,
              color: usesMultiTargetSink ? "#8b5cf6" : "#22d3ee",
            },
            data: {
              edgeKind: usesMultiTargetSink ? "multi-target-sink" : "resolved",
              callSite: step.call_site,
              label: formatCallSiteLabel(step.call_site),
            },
            style: usesMultiTargetSink
              ? {
                  stroke: "#8b5cf6",
                  strokeWidth: 2,
                  strokeDasharray: "6 4",
                }
              : { stroke: "#22d3ee", strokeWidth: 2.1 },
          });
        }
      }
    }
  }

  const hasAnyResolvedPaths = edgeMap.size > 0;

  const truncatedUnresolvedCount = filters.showUnresolved
    ? appendUnresolvedOverlay(response, nodeMap, edgeMap, (sym) => ({
        id: makeSymbolNodeId(sym),
        type: "functionNode",
        position: { x: 0, y: 0 },
        data: {
          category: "intermediate",
          label: sym.fn_name,
          subtitle: sym.display,
          sourceFile: sym.file,
          badge: "Caller",
          symbol: sym,
          identityKey: getSymbolIdentityKey(sym),
        },
      }))
    : 0;

  const q = filters.searchQuery.trim().toLowerCase();
  const allowedCategories = new Set<GraphNodeCategory>();
  if (filters.showChanged) allowedCategories.add("changed");
  if (filters.showDirect) allowedCategories.add("direct");
  if (filters.showIndirect) allowedCategories.add("indirect");
  if (filters.showUnresolved) allowedCategories.add("unresolved");
  if (filters.showDirect || filters.showIndirect || filters.showUnresolved) {
    allowedCategories.add("intermediate");
  }
  if (usesSinkEdge && (filters.showDirect || filters.showIndirect)) {
    allowedCategories.add("sink");
  }

  const visibleNodes = Array.from(nodeMap.values())
    .filter((n) => allowedCategories.has(n.data.category))
    .sort((a, b) => a.id.localeCompare(b.id))
    .map((n) => {
      if (!q) return n;
      const hay =
        `${n.data.label} ${n.data.subtitle} ${n.data.sourceFile} ${n.data.badge}`.toLowerCase();
      return {
        ...n,
        data: { ...n.data, dimmed: !hay.includes(q) },
      };
    });

  const visibleNodeIdsPreIso = new Set(visibleNodes.map((n) => n.id));
  const visibleEdges = Array.from(edgeMap.values())
    .filter(
      (e) =>
        visibleNodeIdsPreIso.has(e.source) &&
        visibleNodeIdsPreIso.has(e.target),
    )
    .sort((a, b) => a.id.localeCompare(b.id));

  const connectedVisibleIds = new Set<string>();
  for (const e of visibleEdges) {
    connectedVisibleIds.add(e.source);
    connectedVisibleIds.add(e.target);
  }
  const isolatedNodeCount = visibleNodes.filter(
    (n) => !connectedVisibleIds.has(n.id),
  ).length;
  const finalVisibleNodes = filters.hideIsolated
    ? visibleNodes.filter((n) => connectedVisibleIds.has(n.id))
    : visibleNodes;

  const layout = runAdaptiveLayout(finalVisibleNodes, visibleEdges, {
    direction: "RL",
    maxRankRows: 6,
    emitFileGroups: false,
    isChangedNode: (n) => Boolean((n as ChangeLensFlowNode).data.isChanged),
    getNodeFile: (n) => (n as ChangeLensFlowNode).data.sourceFile,
    getNodeLabel: (n) => (n as ChangeLensFlowNode).data.label,
  });

  return {
    nodes: layout.nodes,
    edges: visibleEdges,
    components: layout.components,
    fileGroups: [],
    fileMetas: layout.fileMetas,
    bounds: layout.bounds,
    layoutDirection: "RL",
    validTargetCount,
    usesMultiTargetSink,
    resolvedEdgeCount: visibleEdges.filter(
      (e) => e.data?.edgeKind !== "unresolved",
    ).length,
    unresolvedEdgeCount: visibleEdges.filter(
      (e) => e.data?.edgeKind === "unresolved",
    ).length,
    isolatedNodeCount,
    truncatedUnresolvedCount,
    hasAnyResolvedPaths,
    hasGraphData: true,
  };
}

export function computeNodeRelations(
  selectedNode: ChangeLensFlowNode,
  nodes: ChangeLensFlowNode[],
  edges: ChangeLensFlowEdge[],
  response: AnalyzeApiResponse,
): NodeRelations {
  const nodeById = new Map(nodes.map((n) => [n.id, n]));
  const resolvedEdges = edges.filter((e) => e.data?.edgeKind !== "unresolved");

  const directCallers: NodeRelationEntry[] = [];
  const directCallees: NodeRelationEntry[] = [];

  for (const e of resolvedEdges) {
    if (e.target === selectedNode.id) {
      const caller = nodeById.get(e.source);
      if (caller) {
        directCallers.push({
          node: caller,
          callSite: e.data?.callSite,
          hops: 1,
          edgeKind:
            e.data?.edgeKind === "multi-target-sink"
              ? "multi-target-sink"
              : "resolved",
        });
      }
    }
    if (e.source === selectedNode.id) {
      const callee = nodeById.get(e.target);
      if (callee) {
        directCallees.push({
          node: callee,
          callSite: e.data?.callSite,
          hops: 1,
          edgeKind:
            e.data?.edgeKind === "multi-target-sink"
              ? "multi-target-sink"
              : "resolved",
        });
      }
    }
  }

  const visited = new Map<string, number>([[selectedNode.id, 0]]);
  const queue: string[] = [selectedNode.id];
  const indirectCallers: NodeRelationEntry[] = [];
  while (queue.length > 0) {
    const cur = queue.shift()!;
    const curDist = visited.get(cur) ?? 0;
    for (const e of resolvedEdges) {
      if (e.target === cur && !visited.has(e.source)) {
        const nextDist = curDist + 1;
        visited.set(e.source, nextDist);
        queue.push(e.source);
        if (nextDist >= 2) {
          const caller = nodeById.get(e.source);
          if (caller) {
            indirectCallers.push({
              node: caller,
              callSite: e.data?.callSite,
              hops: nextDist,
              edgeKind:
                e.data?.edgeKind === "multi-target-sink"
                  ? "multi-target-sink"
                  : "resolved",
            });
          }
        }
      }
    }
  }

  indirectCallers.sort(
    (a, b) => a.hops - b.hops || a.node.id.localeCompare(b.node.id),
  );
  directCallers.sort((a, b) => a.node.id.localeCompare(b.node.id));
  directCallees.sort((a, b) => a.node.id.localeCompare(b.node.id));

  const unresolvedFromCaller = selectedNode.data.symbol
    ? response.unresolved_calls.filter(
        (u) =>
          getSymbolIdentityKey(u.caller) ===
          getSymbolIdentityKey(selectedNode.data.symbol!),
      )
    : [];

  return {
    directCallers,
    indirectCallers,
    directCallees,
    unresolvedFromCaller,
  };
}

export function generateExplorerInsights(
  response: AnalyzeApiResponse,
  built: BuiltGraphResult,
): ExplorerInsight[] {
  const insights: ExplorerInsight[] = [];
  const stats = response.graph_stats;
  const directCount = response.directly_impacted.length;
  const indirectCount = response.indirectly_impacted.length;
  const unresolvedCount =
    stats?.unresolved_call_count ?? response.unresolved_calls.length;
  const skippedCount =
    stats?.skipped_change_count ?? response.skipped_changes.length;

  if (directCount > 0) {
    insights.push({
      id: "direct-impact",
      tone: "orange",
      title: `${directCount} confirmed direct ${directCount === 1 ? "caller" : "callers"}`,
      description: `ChangeLens resolved ${directCount} ${directCount === 1 ? "function" : "functions"} calling directly into the changed target set (1 hop).`,
    });
  } else if (built.validTargetCount > 0) {
    insights.push({
      id: "no-direct-impact",
      tone: "slate",
      title: "No confirmed direct callers",
      description: `None of the ${built.validTargetCount} matched changed ${built.validTargetCount === 1 ? "function" : "functions"} had a statically resolved unchanged caller in the target snapshot.`,
    });
  }

  if (indirectCount > 0) {
    const maxHops = Math.max(
      ...response.indirectly_impacted.map((i) => i.hop_distance),
    );
    insights.push({
      id: "indirect-impact",
      tone: "violet",
      title: `${indirectCount} indirect ${indirectCount === 1 ? "dependency path" : "dependency paths"} (up to ${maxHops} hops)`,
      description: `Reverse BFS traced ${indirectCount} transitive ${indirectCount === 1 ? "caller" : "callers"} upstream from direct dependents.`,
    });
  }

  if (built.usesMultiTargetSink && built.hasAnyResolvedPaths) {
    insights.push({
      id: "multi-target-sink",
      tone: "violet",
      title: `Grouped under Matched Change Set (${built.validTargetCount})`,
      description:
        "Because multiple changed functions matched and the API omits the final target symbol on path steps, final hops connect to a neutral sink instead of guessing.",
    });
  }

  if (response.analysis_coverage?.analysis_status === "NoSupportedFiles") {
    insights.push({
      id: "no-supported-files",
      tone: "amber",
      title: "No supported source files analyzed",
      description: `All ${response.analysis_coverage.total_changed_files} changed file(s) use unsupported languages or file types (${response.analysis_coverage.unsupported_file_count} excluded), so no dependency graph could be built.`,
    });
  } else if (stats && stats.crate_root_count === 0) {
    insights.push({
      id: "no-crate-roots",
      tone: "amber",
      title: "No crate roots discovered",
      description:
        "Cross-file dependency resolution could not run because zero Cargo crate roots were identified in the target snapshot.",
    });
  }

  if (built.isolatedNodeCount > 0) {
    const isolated = classifyIsolatedChanged(response);
    const testCount = isolated.filter((i) => i.reason === "test-function").length;
    const sameRangeCount = isolated.filter(
      (i) => i.reason === "callers-also-changed",
    ).length;
    const parts: string[] = [];
    if (testCount > 0) parts.push(`${testCount} test`);
    if (sameRangeCount > 0)
      parts.push(`${sameRangeCount} with changed callers only`);
    const detail = parts.length > 0 ? ` (${parts.join(", ")})` : "";
    insights.push({
      id: "isolated-targets",
      tone: "cyan",
      title: `${built.isolatedNodeCount} isolated changed ${built.isolatedNodeCount === 1 ? "function" : "functions"}`,
      description: `Matched changed functions without a confirmed unchanged caller path${detail}. Inspect them in the Isolated Nodes or Full Dependency tab.`,
    });
  }

  if (unresolvedCount > 0) {
    const reasonCounts = new Map<string, number>();
    for (const u of response.unresolved_calls) {
      reasonCounts.set(u.reason, (reasonCounts.get(u.reason) ?? 0) + 1);
    }
    const topReason = Array.from(reasonCounts.entries()).sort(
      (a, b) => b[1] - a[1],
    )[0];
    insights.push({
      id: "unresolved-calls",
      tone: "amber",
      title: `${unresolvedCount.toLocaleString()} unresolved ${unresolvedCount === 1 ? "call" : "calls"} excluded from traversal`,
      description: topReason
        ? `Static analysis conservatively left these unresolved (top reason: ${topReason[0]}, ${topReason[1].toLocaleString()}). Zero resolved impact does not prove no runtime impact exists.`
        : "Static analysis conservatively left these unresolved. Zero resolved impact does not prove no runtime impact exists.",
    });
  }

  if (skippedCount > 0) {
    insights.push({
      id: "skipped-changes",
      tone: "slate",
      title: `${skippedCount} skipped ${skippedCount === 1 ? "change" : "changes"}`,
      description:
        "Some changed-function references (for example deleted, moved, or unowned functions) could not be mapped to a single target-snapshot graph node.",
    });
  }

  return insights;
}