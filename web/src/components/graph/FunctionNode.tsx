import { Handle, Position, useViewport, type NodeProps } from "@xyflow/react";
import {
  AlertTriangle,
  Code2,
  FlaskConical,
  GitBranch,
  GitCommitHorizontal,
  Layers,
  Terminal,
  Unlink,
  Zap,
} from "lucide-react";
import type { ChangeLensFlowNode } from "@/lib/graph-builder";
import { cn } from "@/lib/utils";

const CATEGORY_CONFIG = {
  changed: {
    container:
      "border-teal-300 bg-gradient-to-br from-teal-50/95 to-white hover:border-teal-500 hover:shadow-md shadow-xs",
    bar: "bg-teal-600",
    badge: "border-teal-200 bg-white text-teal-800",
    dot: "bg-teal-600",
    text: "text-teal-700",
    selectedClass: "cl-node-selected-changed",
    handle: "!bg-teal-600",
    Icon: GitCommitHorizontal,
  },
  isolated: {
    container:
      "border-dashed border-cyan-300 bg-gradient-to-br from-cyan-50/60 to-white hover:border-cyan-500 hover:shadow-md shadow-xs",
    bar: "bg-cyan-500",
    badge: "border-cyan-200 bg-cyan-50 text-cyan-800",
    dot: "bg-cyan-500",
    text: "text-cyan-700",
    selectedClass: "cl-node-selected-changed",
    handle: "!bg-cyan-500",
    Icon: Unlink,
  },
  direct: {
    container:
      "border-orange-300 bg-gradient-to-br from-orange-50/95 to-white hover:border-orange-500 hover:shadow-md shadow-xs",
    bar: "bg-orange-500",
    badge: "border-orange-200 bg-white text-orange-800",
    dot: "bg-orange-500",
    text: "text-orange-700",
    selectedClass: "cl-node-selected-direct",
    handle: "!bg-orange-500",
    Icon: Zap,
  },
  indirect: {
    container:
      "border-indigo-300 bg-gradient-to-br from-indigo-50/95 to-white hover:border-violet-500 hover:shadow-md shadow-xs",
    bar: "bg-indigo-600",
    badge: "border-indigo-200 bg-white text-indigo-800",
    dot: "bg-indigo-600",
    text: "text-indigo-700",
    selectedClass: "cl-node-selected-indirect",
    handle: "!bg-indigo-600",
    Icon: GitBranch,
  },
  entry: {
    container:
      "border-emerald-300 bg-emerald-50/95 hover:border-emerald-500 shadow-xs",
    bar: "bg-emerald-600",
    badge: "border-emerald-200 bg-white text-emerald-800",
    dot: "bg-emerald-600",
    text: "text-emerald-700",
    selectedClass: "cl-node-selected-changed",
    handle: "!bg-emerald-600",
    Icon: Terminal,
  },
  test: {
    container:
      "border-dashed border-blue-300 bg-blue-50/70 hover:border-blue-500 shadow-xs",
    bar: "bg-blue-500",
    badge: "border-blue-200 bg-white text-blue-800",
    dot: "bg-blue-500",
    text: "text-blue-700",
    selectedClass: "cl-node-selected-indirect",
    handle: "!bg-blue-500",
    Icon: FlaskConical,
  },
  unchanged: {
    container:
      "border-zinc-300 bg-white hover:border-zinc-400 shadow-xs",
    bar: "bg-zinc-400",
    badge: "border-zinc-200 bg-zinc-50 text-zinc-600",
    dot: "bg-zinc-400",
    text: "text-zinc-600",
    selectedClass: "cl-node-selected-default",
    handle: "!bg-zinc-400",
    Icon: Code2,
  },
  sink: {
    container:
      "border-dashed border-indigo-300 bg-indigo-50/70 hover:border-indigo-500 shadow-xs",
    bar: "bg-indigo-500",
    badge: "border-indigo-200 bg-white text-indigo-800",
    dot: "bg-indigo-500",
    text: "text-indigo-700",
    selectedClass: "cl-node-selected-indirect",
    handle: "!bg-indigo-500",
    Icon: Layers,
  },
  unresolved: {
    container:
      "border-dashed border-amber-300 bg-amber-50/90 hover:border-amber-500 shadow-xs",
    bar: "bg-amber-500",
    badge: "border-amber-200 bg-white text-amber-800",
    dot: "bg-amber-500",
    text: "text-amber-700",
    selectedClass: "cl-node-selected-default",
    handle: "!bg-amber-500",
    Icon: AlertTriangle,
  },
  intermediate: {
    container:
      "border-zinc-300 bg-white hover:border-zinc-400 shadow-xs",
    bar: "bg-zinc-400",
    badge: "border-zinc-200 bg-zinc-50 text-zinc-600",
    dot: "bg-zinc-400",
    text: "text-zinc-600",
    selectedClass: "cl-node-selected-default",
    handle: "!bg-zinc-400",
    Icon: Code2,
  },
} as const;

export function FunctionNode({
  data,
  selected,
  sourcePosition = Position.Right,
  targetPosition = Position.Left,
}: NodeProps<ChangeLensFlowNode>) {
  const { zoom } = useViewport();
  const isLowZoom = zoom < 0.42;
  const cfg = CATEGORY_CONFIG[data.category] ?? CATEGORY_CONFIG.unchanged;
  const Icon = cfg.Icon;

  return (
    <div
      title={`${data.subtitle}\n${data.sourceFile} · ${data.badge}`}
      className={cn(
        "group relative w-[224px] h-[66px] overflow-hidden rounded-xl border transition-all duration-150 hover:-translate-y-0.5",
        cfg.container,
        selected && cfg.selectedClass,
        data.dimmed && "opacity-25 saturate-50",
      )}
    >
      <div
        aria-hidden="true"
        className={cn("absolute inset-y-0 left-0 w-[3.5px]", cfg.bar)}
      />

      <Handle
        type="target"
        position={targetPosition}
        className={cn(
          "!h-2 !w-2 !border !border-white opacity-90 transition-transform group-hover:scale-125",
          cfg.handle,
        )}
      />

      {isLowZoom ? (
        <div className="flex h-full items-center gap-2 pl-4 pr-3">
          <span className={cn("h-2.5 w-2.5 shrink-0 rounded-full", cfg.dot)} />
          <span className="truncate font-mono text-sm font-bold text-zinc-900">
            {data.label}
          </span>
        </div>
      ) : (
        <div className="flex h-full flex-col justify-between py-2 pl-3.5 pr-2.5">
          <div className="flex min-w-0 items-center gap-1.5">
            <Icon className={cn("h-3.5 w-3.5 shrink-0", cfg.text)} />
            <span className="truncate font-mono text-[12px] font-semibold text-zinc-900">
              {data.label}
            </span>
          </div>

          <div className="flex min-w-0 items-center justify-between gap-2">
            <span className="truncate font-mono text-[9.5px] text-zinc-600">
              {data.sourceFile}
            </span>
            <span
              className={cn(
                "max-w-[90px] shrink-0 truncate rounded border px-1.5 py-[1px] font-mono text-[8.5px] font-medium",
                cfg.badge,
              )}
            >
              {data.badge}
            </span>
          </div>
        </div>
      )}

      <Handle
        type="source"
        position={sourcePosition}
        className={cn(
          "!h-2 !w-2 !border !border-white opacity-90 transition-transform group-hover:scale-125",
          cfg.handle,
        )}
      />
    </div>
  );
}
