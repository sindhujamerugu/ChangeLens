import type { Node, NodeProps } from "@xyflow/react";

export interface FileGroupNodeData extends Record<string, unknown> {
  file: string;
  nodeCount: number;
  changedCount: number;
  width: number;
  height: number;
  dimmed?: boolean;
}

export type FileGroupFlowNode = Node<FileGroupNodeData, "fileGroup">;

/**
 * Subtle non-interactive cluster backdrop rendered behind co-located functions
 * from the same source file inside a connected component.
 */
export function FileGroupNode({ data }: NodeProps<FileGroupFlowNode>) {
  return (
    <div
      style={{ width: data.width, height: data.height }}
      className={`pointer-events-none rounded-2xl border border-slate-accent/20 bg-surface/35 px-3 py-2 transition-opacity duration-200 ${
        data.dimmed ? "opacity-20" : "opacity-100"
      }`}
    >
      <div className="flex items-center justify-between gap-2 font-mono text-[10px]">
        <span className="truncate font-semibold text-ink-muted">
          {data.file}
        </span>
        <span className="shrink-0 rounded bg-canvas/70 px-1.5 py-0.5 text-[9px] text-ink-subtle">
          {data.nodeCount}
          {data.changedCount > 0 ? ` · ${data.changedCount} chg` : ""}
        </span>
      </div>
    </div>
  );
}