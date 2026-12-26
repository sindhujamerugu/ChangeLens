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

export function FileGroupNode({ data }: NodeProps<FileGroupFlowNode>) {
  return (
    <div
      style={{ width: data.width, height: data.height }}
      className={`pointer-events-none rounded-xl border border-zinc-300/80 bg-white/60 px-3 py-2 shadow-xs transition-opacity duration-200 ${
        data.dimmed ? "opacity-20" : "opacity-100"
      }`}
    >
      <div className="flex items-center justify-between gap-2 font-mono text-[10px]">
        <span className="truncate font-semibold text-zinc-700">
          {data.file}
        </span>
        <span className="shrink-0 rounded border border-zinc-200 bg-zinc-100 px-1.5 py-0.5 text-[9px] text-zinc-600">
          {data.nodeCount}
          {data.changedCount > 0 ? ` · ${data.changedCount} chg` : ""}
        </span>
      </div>
    </div>
  );
}
