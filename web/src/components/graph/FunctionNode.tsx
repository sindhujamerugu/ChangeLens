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
      "border-cyan-accent/60 bg-[#0d1822]/95 hover:border-cyan-accent",
    bar: "bg-cyan-accent",
    badge: "border-cyan-accent/35 bg-cyan-accent/12 text-cyan-200",
    dot: "bg-cyan-accent",
    text: "text-cyan-200",
    selectedClass: "cl-node-selected-changed",
    handle: "!bg-cyan-accent",
    Icon: GitCommitHorizontal,
  },
  isolated: {
    container:
      "border-dashed border-cyan-accent/45 bg-[#0d151e]/95 hover:border-cyan-accent/80",
    bar: "bg-cyan-accent/65",
    badge: "border-cyan-accent/30 bg-cyan-accent/10 text-cyan-200",
    dot: "bg-cyan-accent/75",
    text: "text-cyan-300",
    selectedClass: "cl-node-selected-changed",
    handle: "!bg-cyan-accent",
    Icon: Unlink,
  },
  direct: {
    container:
      "border-orange-accent/65 bg-[#1e130c]/95 hover:border-orange-accent",
    bar: "bg-orange-accent",
    badge: "border-orange-accent/40 bg-orange-accent/12 text-orange-200",
    dot: "bg-orange-accent",
    text: "text-orange-200",
    selectedClass: "cl-node-selected-direct",
    handle: "!bg-orange-accent",
    Icon: Zap,
  },
  indirect: {
    container:
      "border-violet-accent/65 bg-[#161024]/95 hover:border-violet-accent",
    bar: "bg-violet-accent",
    badge: "border-violet-accent/40 bg-violet-accent/15 text-violet-200",
    dot: "bg-violet-accent",
    text: "text-violet-200",
    selectedClass: "cl-node-selected-indirect",
    handle: "!bg-violet-accent",
    Icon: GitBranch,
  },
  entry: {
    container:
      "border-emerald-accent/60 bg-[#0d1c17]/95 hover:border-emerald-accent",
    bar: "bg-emerald-accent",
    badge: "border-emerald-accent/35 bg-emerald-accent/12 text-emerald-200",
    dot: "bg-emerald-accent",
    text: "text-emerald-200",
    selectedClass: "cl-node-selected-changed",
    handle: "!bg-emerald-accent",
    Icon: Terminal,
  },
  test: {
    container:
      "border-dashed border-blue-accent/45 bg-[#0e1422]/90 hover:border-blue-accent/75",
    bar: "bg-blue-accent/65",
    badge: "border-blue-accent/30 bg-blue-accent/10 text-blue-200",
    dot: "bg-blue-accent/80",
    text: "text-blue-200",
    selectedClass: "cl-node-selected-indirect",
    handle: "!bg-blue-accent",
    Icon: FlaskConical,
  },
  unchanged: {
    container:
      "border-slate-accent/40 bg-[#10141d]/95 hover:border-border-strong",
    bar: "bg-slate-accent/70",
    badge: "border-border-strong bg-canvas/70 text-ink-muted",
    dot: "bg-slate-accent",
    text: "text-ink-secondary",
    selectedClass: "cl-node-selected-default",
    handle: "!bg-slate-accent",
    Icon: Code2,
  },
  sink: {
    container:
      "border-dashed border-violet-accent/70 bg-violet-accent/12 hover:border-violet-accent",
    bar: "bg-violet-accent",
    badge: "border-violet-accent/40 bg-canvas/75 text-violet-100",
    dot: "bg-violet-accent",
    text: "text-violet-200",
    selectedClass: "cl-node-selected-indirect",
    handle: "!bg-violet-accent",
    Icon: Layers,
  },
  unresolved: {
    container:
      "border-dashed border-amber-accent/55 bg-[#191610]/95 hover:border-amber-accent",
    bar: "bg-amber-accent",
    badge: "border-amber-accent/35 bg-amber-accent/12 text-amber-200",
    dot: "bg-amber-accent",
    text: "text-amber-200",
    selectedClass: "cl-node-selected-default",
    handle: "!bg-amber-accent",
    Icon: AlertTriangle,
  },
  // Legacy alias kept compatible with existing graph-builder callers/tests.
  intermediate: {
    container:
      "border-slate-accent/40 bg-[#10141d]/95 hover:border-border-strong",
    bar: "bg-slate-accent/70",
    badge: "border-border-strong bg-canvas/70 text-ink-muted",
    dot: "bg-slate-accent",
    text: "text-ink-secondary",
    selectedClass: "cl-node-selected-default",
    handle: "!bg-slate-accent",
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
        "group relative w-[224px] h-[66px] overflow-hidden rounded-xl border backdrop-blur-sm transition-all duration-150",
        cfg.container,
        selected && cfg.selectedClass,
        data.dimmed && "opacity-20 saturate-50",
      )}
    >
      {/* Left accent rail — crisp semantic cue at every zoom level */}
      <div
        aria-hidden="true"
        className={cn("absolute inset-y-0 left-0 w-[3px]", cfg.bar)}
      />

      <Handle
        type="target"
        position={targetPosition}
        className={cn(
          "!h-2 !w-2 !border !border-canvas opacity-80 transition-transform group-hover:scale-125",
          cfg.handle,
        )}
      />

      {isLowZoom ? (
        <div className="flex h-full items-center gap-2 pl-4 pr-3">
          <span className={cn("h-2.5 w-2.5 shrink-0 rounded-full", cfg.dot)} />
          <span className="truncate font-mono text-sm font-bold text-ink">
            {data.label}
          </span>
        </div>
      ) : (
        <div className="flex h-full flex-col justify-between py-2 pl-3.5 pr-2.5">
          {/* Function name + icon */}
          <div className="flex items-center gap-1.5 min-w-0">
            <Icon className={cn("h-3.5 w-3.5 shrink-0", cfg.text)} />
            <span className="truncate font-mono text-[12px] font-semibold text-ink">
              {data.label}
            </span>
          </div>

          {/* File context + compact status badge */}
          <div className="flex items-center justify-between gap-2 min-w-0">
            <span className="truncate font-mono text-[9.5px] text-ink-muted">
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
          "!h-2 !w-2 !border !border-canvas opacity-80 transition-transform group-hover:scale-125",
          cfg.handle,
        )}
      />
    </div>
  );
}