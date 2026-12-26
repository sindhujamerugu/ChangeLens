import {
  BaseEdge,
  EdgeLabelRenderer,
  getSmoothStepPath,
  type EdgeProps,
} from "@xyflow/react";
import { useState } from "react";
import type { ChangeLensFlowEdge } from "@/lib/graph-builder";

/**
 * Custom edge renderer that:
 * - Routes genuine self-loops (e.g. recursive functions) in a crisp loop arc above the card.
 * - Uses smooth stepped paths with clean directional arrowheads for all normal edges.
 * - Shows subtle hover highlights and optional call-site labels without cluttering zoom-out views.
 */
export function DependencyEdge({
  id,
  source,
  target,
  sourceX,
  sourceY,
  targetX,
  targetY,
  sourcePosition,
  targetPosition,
  style,
  markerEnd,
  data,
}: EdgeProps<ChangeLensFlowEdge>) {
  const [hovered, setHovered] = useState(false);
  const isSelfLoop = source === target;
  const showLabel = Boolean(data?.showLabel || hovered);
  const labelText = isSelfLoop
    ? data?.label
      ? `recursive · ${data.label}`
      : "recursive"
    : data?.label;

  let edgePath: string;
  let labelX: number;
  let labelY: number;

  if (isSelfLoop) {
    // Draw a neat arc cleanly above the node card so recursive calls never hide inside it.
    const centerX = (sourceX + targetX) / 2;
    const topY = Math.min(sourceY, targetY);
    const loopH = 54;
    const loopSpread = 48;
    edgePath = `M ${sourceX} ${sourceY} C ${sourceX - loopSpread} ${topY - loopH}, ${targetX + loopSpread} ${topY - loopH}, ${targetX} ${targetY}`;
    labelX = centerX;
    labelY = topY - loopH + 6;
  } else {
    const [path, lx, ly] = getSmoothStepPath({
      sourceX,
      sourceY,
      sourcePosition,
      targetX,
      targetY,
      targetPosition,
      borderRadius: 12,
    });
    edgePath = path;
    labelX = lx;
    labelY = ly;
  }

  const baseOpacity =
    typeof style?.opacity === "number" ? style.opacity : 0.82;
  const baseWidth =
    typeof style?.strokeWidth === "number" ? style.strokeWidth : 1.7;

  return (
    <>
      {/* Invisible wide hit-area for effortless hover interaction */}
      <path
        d={edgePath}
        fill="none"
        stroke="transparent"
        strokeWidth={14}
        onMouseEnter={() => setHovered(true)}
        onMouseLeave={() => setHovered(false)}
      />
      <BaseEdge
        id={id}
        path={edgePath}
        markerEnd={markerEnd}
        style={{
          ...style,
          opacity: hovered ? 1 : baseOpacity,
          strokeWidth: hovered ? Math.max(2.6, baseWidth + 0.8) : baseWidth,
          filter: hovered
            ? "drop-shadow(0 0 5px rgba(124, 58, 237, 0.38))"
            : style?.filter,
        }}
      />
      {showLabel && labelText && (
        <EdgeLabelRenderer>
          <div
            style={{
              position: "absolute",
              transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)`,
              pointerEvents: "none",
            }}
            className="rounded-md border border-border-strong bg-surface/95 px-1.5 py-0.5 font-mono text-[9px] text-ink-secondary shadow-md backdrop-blur-sm"
          >
            {labelText}
          </div>
        </EdgeLabelRenderer>
      )}
    </>
  );
}