import { ArrowDown, GitCommitHorizontal } from "lucide-react";
import { CallSiteCoord } from "@/components/evidence/EvidenceCoord";
import type { CallStepDto } from "@/types/api";
import { getSymbolIdentityKey } from "@/lib/utils";

interface DependencyPathViewProps {
  steps: CallStepDto[];
  hopDistance: number;
}

/**
 * Renders `ImpactedFunctionDto.path_to_changed` in verified caller-to-callee order
 * (matching `src/impact.rs:363-394`). The target changed function itself is omitted
 * from `path_to_changed` by the backend and is never guessed here.
 */
export function DependencyPathView({
  steps,
  hopDistance,
}: DependencyPathViewProps) {
  if (steps.length === 0) {
    return (
      <p className="text-xs text-ink-muted">
        No caller-to-callee path steps returned by the backend.
      </p>
    );
  }

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between text-[11px] text-ink-subtle">
        <span>Caller → Callee evidence chain</span>
        <span className="font-mono text-cyan-300">
          {hopDistance} {hopDistance === 1 ? "hop" : "hops"}
        </span>
      </div>

      <ol className="space-y-1.5">
        {steps.map((step, index) => {
          const isFirst = index === 0;
          const isLast = index === steps.length - 1;
          return (
            <li
              key={`${getSymbolIdentityKey(step.caller)}:${step.call_site.file}:${step.call_site.start_line}:${step.call_site.start_col}`}
              className="space-y-1.5"
            >
              <div className="rounded-xl border border-border-subtle bg-canvas/70 p-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-mono text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                    Step {index + 1}
                    {isFirst ? " · Impacted Function" : ""}
                    {isLast ? " · Direct Caller of Change" : ""}
                  </span>
                  <CallSiteCoord callSite={step.call_site} />
                </div>
                <p className="mt-1.5 break-all font-mono text-xs text-ink">
                  {step.caller.display}
                </p>
              </div>

              {!isLast && (
                <div className="flex items-center gap-1.5 pl-4 text-[10px] text-ink-subtle">
                  <ArrowDown className="h-3 w-3 text-cyan-accent/80" />
                  <span>calls next step</span>
                </div>
              )}
            </li>
          );
        })}

        <li className="space-y-1.5">
          <div className="flex items-center gap-1.5 pl-4 text-[10px] text-ink-subtle">
            <ArrowDown className="h-3 w-3 text-violet-accent/80" />
            <span>calls matched changed function</span>
          </div>
          <div className="flex items-center gap-2 rounded-xl border border-dashed border-violet-accent/40 bg-violet-accent/5 px-3 py-2.5 text-xs text-violet-200">
            <GitCommitHorizontal className="h-4 w-4 shrink-0 text-violet-accent" />
            <span>
              Changed function target (target symbol identity is not included in{" "}
              <code className="font-mono text-[11px]">path_to_changed</code>).
            </span>
          </div>
        </li>
      </ol>
    </div>
  );
}
