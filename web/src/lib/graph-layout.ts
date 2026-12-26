import dagre from "@dagrejs/dagre";
import { Position, type Edge, type Node } from "@xyflow/react";

export const COMPACT_NODE_WIDTH = 224;
export const COMPACT_NODE_HEIGHT = 66;

export interface GraphComponentMeta {
  id: string;
  index: number;
  label: string;
  nodeIds: string[];
  nodeCount: number;
  edgeCount: number;
  changedCount: number;
  files: string[];
  bounds: { x: number; y: number; width: number; height: number };
}

export interface GraphFileMeta {
  file: string;
  nodeIds: string[];
  nodeCount: number;
  changedCount: number;
}

export interface FileGroupBox {
  id: string;
  file: string;
  nodeCount: number;
  changedCount: number;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface AdaptiveLayoutOptions {
  /** Edge direction passed to Dagre: `"LR"` preserves left-to-right caller → callee; `"RL"` shows Change → Impact left-to-right. */
  direction: "LR" | "RL";
  /** Group multi-node sub-columns inside very tall ranks to avoid vertical skyscrapers. */
  maxRankRows?: number;
  /** Generate subtle file-cluster frames around co-located files inside each component. */
  emitFileGroups?: boolean;
  /** Optional helper to classify whether a node counts as changed for metadata. */
  isChangedNode?: (node: Node) => boolean;
  /** Optional helper to extract source file path for clustering/metadata. */
  getNodeFile?: (node: Node) => string;
  /** Optional helper to extract a human-friendly component label. */
  getNodeLabel?: (node: Node) => string;
}

export interface AdaptiveLayoutResult<N extends Node> {
  nodes: N[];
  components: GraphComponentMeta[];
  fileGroups: FileGroupBox[];
  fileMetas: GraphFileMeta[];
  bounds: { width: number; height: number };
}

function getCommonFile(files: string[]): string {
  if (files.length === 0) return "";
  if (files.length === 1) return files[0];
  return `${files[0]} (+${files.length - 1})`;
}

/**
 * Adaptive component-aware layout:
 * - Decomposes disconnected components via undirected BFS.
 * - Runs Dagre independently on each component (preserving caller → callee hierarchy & self-loops).
 * - Wraps excessively tall rank columns into compact sub-columns (grouped by source file) so
 *   80+ node architectural components stay readable (~1.4:1) instead of 12,000px skyscrapers.
 * - Packs components into a balanced multi-column masonry grid.
 * - Places degree-0 isolated nodes in a separate clean band below all connected components.
 */
export function runAdaptiveLayout<N extends Node, E extends Edge>(
  nodes: N[],
  edges: E[],
  options: AdaptiveLayoutOptions,
): AdaptiveLayoutResult<N> {
  if (nodes.length === 0) {
    return {
      nodes: [],
      components: [],
      fileGroups: [],
      fileMetas: [],
      bounds: { width: 0, height: 0 },
    };
  }

  const {
    direction,
    maxRankRows = 6,
    emitFileGroups = false,
    isChangedNode = () => false,
    getNodeFile = () => "",
    getNodeLabel = (n) => n.id,
  } = options;

  const sourcePosition = direction === "LR" ? Position.Right : Position.Left;
  const targetPosition = direction === "LR" ? Position.Left : Position.Right;

  const nodeById = new Map(nodes.map((n) => [n.id, n]));
  const adj = new Map<string, Set<string>>();
  const edgesBySource = new Map<string, E[]>();
  const connectedIds = new Set<string>();

  for (const edge of edges) {
    if (!nodeById.has(edge.source) || !nodeById.has(edge.target)) continue;
    connectedIds.add(edge.source);
    connectedIds.add(edge.target);
    if (!adj.has(edge.source)) adj.set(edge.source, new Set());
    if (!adj.has(edge.target)) adj.set(edge.target, new Set());
    adj.get(edge.source)!.add(edge.target);
    adj.get(edge.target)!.add(edge.source);
    if (!edgesBySource.has(edge.source)) edgesBySource.set(edge.source, []);
    edgesBySource.get(edge.source)!.push(edge);
  }

  const isolatedNodes = nodes.filter((n) => !connectedIds.has(n.id));

  // Build file meta index across all visible nodes.
  const fileIndexMap = new Map<string, { ids: string[]; changed: number }>();
  for (const n of nodes) {
    const f = getNodeFile(n) || "(other)";
    if (!fileIndexMap.has(f)) fileIndexMap.set(f, { ids: [], changed: 0 });
    const entry = fileIndexMap.get(f)!;
    entry.ids.push(n.id);
    if (isChangedNode(n)) entry.changed += 1;
  }
  const fileMetas: GraphFileMeta[] = Array.from(fileIndexMap.entries())
    .map(([file, v]) => ({
      file,
      nodeIds: v.ids.sort(),
      nodeCount: v.ids.length,
      changedCount: v.changed,
    }))
    .sort((a, b) => b.nodeCount - a.nodeCount || a.file.localeCompare(b.file));

  // Decompose weakly connected components deterministically.
  const visited = new Set<string>();
  const rawComponents: { ids: string[]; edges: E[] }[] = [];
  for (const id of Array.from(connectedIds).sort()) {
    if (visited.has(id)) continue;
    const compIds: string[] = [];
    const compEdges: E[] = [];
    const queue = [id];
    visited.add(id);
    while (queue.length > 0) {
      const cur = queue.shift()!;
      compIds.push(cur);
      for (const e of edgesBySource.get(cur) ?? []) {
        compEdges.push(e);
      }
      for (const nbr of adj.get(cur) ?? []) {
        if (!visited.has(nbr)) {
          visited.add(nbr);
          queue.push(nbr);
        }
      }
    }
    compIds.sort();
    rawComponents.push({ ids: compIds, edges: compEdges });
  }

  // Largest components first; deterministic tie-breaker by smallest node ID.
  rawComponents.sort(
    (a, b) => b.ids.length - a.ids.length || a.ids[0].localeCompare(b.ids[0]),
  );

  // Lay out each component using Dagre + rank-column wrapping for skyscrapers.
  const laidOutComps: {
    index: number;
    ids: string[];
    edgeCount: number;
    changedCount: number;
    files: string[];
    label: string;
    nodes: N[];
    width: number;
    height: number;
    localFileGroups: FileGroupBox[];
  }[] = [];

  rawComponents.forEach((comp, idx) => {
    const g = new dagre.graphlib.Graph();
    g.setDefaultEdgeLabel(() => ({}));
    g.setGraph({
      rankdir: direction,
      nodesep: 28,
      ranksep: 88,
      marginx: 12,
      marginy: 12,
    });

    for (const id of comp.ids) {
      g.setNode(id, {
        width: COMPACT_NODE_WIDTH,
        height: COMPACT_NODE_HEIGHT,
      });
    }
    for (const e of comp.edges) {
      g.setEdge(e.source, e.target);
    }
    dagre.layout(g);

    // Group nodes by approximate Dagre rank column (x coordinate bucket).
    const rawCoords = comp.ids.map((id) => {
      const pos = g.node(id) as { x: number; y: number } | undefined;
      return {
        id,
        x: pos ? pos.x - COMPACT_NODE_WIDTH / 2 : 0,
        y: pos ? pos.y - COMPACT_NODE_HEIGHT / 2 : 0,
      };
    });

    const rankBuckets = new Map<number, typeof rawCoords>();
    for (const rc of rawCoords) {
      const bucket = Math.round(rc.x / 100) * 100;
      if (!rankBuckets.has(bucket)) rankBuckets.set(bucket, []);
      rankBuckets.get(bucket)!.push(rc);
    }

    const sortedBucketKeys = Array.from(rankBuckets.keys()).sort((a, b) =>
      direction === "LR" ? a - b : b - a,
    );

    const needsWrap = sortedBucketKeys.some(
      (k) => (rankBuckets.get(k)?.length ?? 0) > maxRankRows,
    );

    const finalCoords = new Map<string, { x: number; y: number }>();

    if (!needsWrap) {
      for (const rc of rawCoords) {
        finalCoords.set(rc.id, { x: rc.x, y: rc.y });
      }
    } else {
      // Wrap tall rank columns into compact sub-columns sorted by (source file, original y).
      let cursorX = 0;
      const subColGapX = 30;
      const rankGapX = 92;
      const rowGapY = 26;

      // Determine the tallest wrapped column height so shorter ranks align cleanly.
      const bucketPlans = sortedBucketKeys.map((bk) => {
        const items = [...rankBuckets.get(bk)!].sort((a, b) => {
          const fa = getNodeFile(nodeById.get(a.id)!);
          const fb = getNodeFile(nodeById.get(b.id)!);
          return fa.localeCompare(fb) || a.y - b.y;
        });
        const maxRows = Math.min(
          Math.max(maxRankRows, Math.ceil(Math.sqrt(items.length) * 1.15)),
          Math.max(maxRankRows, 9),
        );
        const subCols = Math.ceil(items.length / maxRows);
        const rowsPerCol = Math.ceil(items.length / subCols);
        const height =
          rowsPerCol * COMPACT_NODE_HEIGHT +
          Math.max(0, rowsPerCol - 1) * rowGapY;
        const width =
          subCols * COMPACT_NODE_WIDTH + Math.max(0, subCols - 1) * subColGapX;
        return { items, subCols, rowsPerCol, height, width };
      });

      const maxCompHeight = Math.max(...bucketPlans.map((p) => p.height));

      for (const plan of bucketPlans) {
        const offsetY = Math.max(0, Math.round((maxCompHeight - plan.height) / 2));
        plan.items.forEach((item, i) => {
          const col = Math.floor(i / plan.rowsPerCol);
          const row = i % plan.rowsPerCol;
          finalCoords.set(item.id, {
            x: cursorX + col * (COMPACT_NODE_WIDTH + subColGapX),
            y: offsetY + row * (COMPACT_NODE_HEIGHT + rowGapY),
          });
        });
        cursorX += plan.width + rankGapX;
      }

      // If RL direction, mirror rank order so Change stays on the left.
      if (direction === "RL") {
        let maxX = 0;
        for (const pt of finalCoords.values()) {
          maxX = Math.max(maxX, pt.x);
        }
        for (const [id, pt] of finalCoords) {
          finalCoords.set(id, { x: maxX - pt.x, y: pt.y });
        }
      }
    }

    // Normalize component origin to (0, 0) and compute metadata.
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    const filesSet = new Set<string>();
    let changedCount = 0;
    const inDeg = new Map<string, number>();
    for (const e of comp.edges) {
      if (e.source !== e.target) {
        inDeg.set(e.target, (inDeg.get(e.target) ?? 0) + 1);
      }
    }

    const compNodes: N[] = comp.ids.map((id) => {
      const node = nodeById.get(id)!;
      const pt = finalCoords.get(id) ?? { x: 0, y: 0 };
      minX = Math.min(minX, pt.x);
      minY = Math.min(minY, pt.y);
      maxX = Math.max(maxX, pt.x + COMPACT_NODE_WIDTH);
      maxY = Math.max(maxY, pt.y + COMPACT_NODE_HEIGHT);
      const f = getNodeFile(node);
      if (f) filesSet.add(f);
      if (isChangedNode(node)) changedCount += 1;
      return {
        ...node,
        sourcePosition,
        targetPosition,
        position: pt,
      };
    });

    const normalizedNodes = compNodes.map((n) => ({
      ...n,
      position: { x: n.position.x - minX, y: n.position.y - minY },
    }));

    // Choose a clean component label from root/hub node.
    const rootCandidate =
      comp.ids.find((id) => (inDeg.get(id) ?? 0) === 0) ?? comp.ids[0];
    const files = Array.from(filesSet).sort();
    const label = `${getNodeLabel(nodeById.get(rootCandidate)!)} (${comp.ids.length})`;

    // Optional file-group backdrop boxes for files with >= 3 nodes in this component.
    const localFileGroups: FileGroupBox[] = [];
    if (emitFileGroups && comp.ids.length >= 4) {
      const byFile = new Map<string, N[]>();
      for (const n of normalizedNodes) {
        const f = getNodeFile(n);
        if (!f) continue;
        if (!byFile.has(f)) byFile.set(f, []);
        byFile.get(f)!.push(n);
      }
      for (const [file, groupNodes] of byFile) {
        if (groupNodes.length < 3) continue;
        let gx1 = Infinity,
          gy1 = Infinity,
          gx2 = -Infinity,
          gy2 = -Infinity;
        let gChanged = 0;
        for (const gn of groupNodes) {
          gx1 = Math.min(gx1, gn.position.x);
          gy1 = Math.min(gy1, gn.position.y);
          gx2 = Math.max(gx2, gn.position.x + COMPACT_NODE_WIDTH);
          gy2 = Math.max(gy2, gn.position.y + COMPACT_NODE_HEIGHT);
          if (isChangedNode(gn)) gChanged += 1;
        }
        // Only emit a cluster frame if it stays reasonably tight (not spanning the whole graph).
        const areaRatio =
          ((gx2 - gx1) * (gy2 - gy1)) /
          Math.max(1, (maxX - minX) * (maxY - minY));
        if (byFile.size > 1 && areaRatio < 0.72) {
          localFileGroups.push({
            id: `fg:${idx}:${file}`,
            file,
            nodeCount: groupNodes.length,
            changedCount: gChanged,
            x: gx1 - 16,
            y: gy1 - 30,
            width: gx2 - gx1 + 32,
            height: gy2 - gy1 + 46,
          });
        }
      }
    }

    laidOutComps.push({
      index: idx,
      ids: comp.ids,
      edgeCount: comp.edges.length,
      changedCount,
      files,
      label: files.length > 0 ? `${getNodeLabel(nodeById.get(rootCandidate)!)} · ${getCommonFile(files)}` : label,
      nodes: normalizedNodes,
      width: Math.max(COMPACT_NODE_WIDTH, maxX - minX),
      height: Math.max(COMPACT_NODE_HEIGHT, maxY - minY),
      localFileGroups,
    });
  });

  // Pack components using balanced shelf packing based on total area.
  const gapX = 96;
  const gapY = 84;
  const totalArea = laidOutComps.reduce(
    (acc, c) => acc + (c.width + gapX) * (c.height + gapY),
    0,
  );
  const widest =
    laidOutComps.length > 0
      ? Math.max(...laidOutComps.map((c) => c.width))
      : 0;
  const targetRowWidth =
    laidOutComps.length <= 1
      ? widest
      : Math.max(widest, Math.min(3400, Math.round(Math.sqrt(totalArea * 1.45))));

  let cursorX = 0;
  let cursorY = 0;
  let rowHeight = 0;
  let totalMaxX = 0;
  let totalMaxY = 0;
  const placedById = new Map<string, N>();
  const components: GraphComponentMeta[] = [];
  const fileGroups: FileGroupBox[] = [];

  for (const comp of laidOutComps) {
    if (cursorX > 0 && cursorX + comp.width > targetRowWidth) {
      cursorX = 0;
      cursorY += rowHeight + gapY;
      rowHeight = 0;
    }

    for (const n of comp.nodes) {
      placedById.set(n.id, {
        ...n,
        position: { x: cursorX + n.position.x, y: cursorY + n.position.y },
      });
    }
    for (const fg of comp.localFileGroups) {
      fileGroups.push({
        ...fg,
        x: cursorX + fg.x,
        y: cursorY + fg.y,
      });
    }

    components.push({
      id: `comp-${comp.index}`,
      index: comp.index,
      label: comp.label,
      nodeIds: comp.ids,
      nodeCount: comp.ids.length,
      edgeCount: comp.edgeCount,
      changedCount: comp.changedCount,
      files: comp.files,
      bounds: {
        x: cursorX,
        y: cursorY,
        width: comp.width,
        height: comp.height,
      },
    });

    cursorX += comp.width + gapX;
    totalMaxX = Math.max(totalMaxX, cursorX - gapX);
    rowHeight = Math.max(rowHeight, comp.height);
    totalMaxY = Math.max(totalMaxY, cursorY + rowHeight);
  }

  // Place isolated degree-0 nodes in a separate clean horizontal band below connected components.
  if (isolatedNodes.length > 0) {
    const startY = totalMaxY > 0 ? totalMaxY + 110 : 0;
    const cols = Math.max(
      1,
      Math.min(6, Math.ceil(Math.sqrt(isolatedNodes.length * 1.4))),
    );
    const isoGapX = 28;
    const isoGapY = 22;
    isolatedNodes.forEach((node, i) => {
      const col = i % cols;
      const row = Math.floor(i / cols);
      const x = col * (COMPACT_NODE_WIDTH + isoGapX);
      const y = startY + row * (COMPACT_NODE_HEIGHT + isoGapY);
      placedById.set(node.id, {
        ...node,
        sourcePosition,
        targetPosition,
        position: { x, y },
      });
      totalMaxX = Math.max(totalMaxX, x + COMPACT_NODE_WIDTH);
      totalMaxY = Math.max(totalMaxY, y + COMPACT_NODE_HEIGHT);
    });
  }

  return {
    nodes: nodes.map((n) => placedById.get(n.id)!),
    components,
    fileGroups,
    fileMetas,
    bounds: { width: Math.round(totalMaxX), height: Math.round(totalMaxY) },
  };
}