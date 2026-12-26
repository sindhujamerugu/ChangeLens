import {
  AlertTriangle,
  GitBranch,
  Info,
  Lightbulb,
  Sparkles,
  Zap,
} from "lucide-react";
import type { ExplorerInsight } from "@/lib/graph-builder";
import { cn } from "@/lib/utils";
import type { GraphStatsDto } from "@/types/api";

interface ImpactInsightsProps {
  insights: ExplorerInsight[];
  graphStats: GraphStatsDto;
}

const TONE_STYLE: Record<
  ExplorerInsight["tone"],
  { border: string; iconWrap: string; Icon: typeof Info }
> = {
  cyan: {
    border: "border-cyan-accent/30 bg-cyan-accent/5",
    iconWrap: "bg-cyan-accent/15 text-cyan-200",
    Icon: Sparkles,
  },
  orange: {
    border: "border-orange-accent/35 bg-orange-accent/5",
    iconWrap: "bg-orange-accent/15 text-orange-200",
    Icon: Zap,
  },
  violet: {
    border: "border-violet-accent/35 bg-violet-accent/5",
    iconWrap: "bg-violet-accent/15 text-violet-200",
    Icon: GitBranch,
  },
  amber: {
    border: "border-amber-accent/35 bg-amber-accent/5",
    iconWrap: "bg-amber-accent/15 text-amber-200",
    Icon: AlertTriangle,
  },
  slate: {
    border: "border-border-subtle bg-canvas/55",
    iconWrap: "bg-surface-elevated text-ink-secondary",
    Icon: Info,
  },
};

export function ImpactInsights({ insights, graphStats }: ImpactInsightsProps) {
  return (
    <section
      aria-label="Key insights and graph summary"
      className="surface-card space-y-4 rounded-2xl p-5"
    >
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex items-center gap-2">
          <span className="flex h-7 w-7 items-center justify-center rounded-lg border border-cyan-accent/30 bg-cyan-accent/10 text-cyan-200">
            <Lightbulb className="h-3.5 w-3.5" />
          </span>
          <div>
            <h3 className="text-sm font-semibold text-ink">Key Insights</h3>
            <p className="text-[11px] text-ink-subtle">
              Plain-language explanations derived strictly from backend analysis
              data
            </p>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2 font-mono text-[10px] text-ink-muted">
          <span className="rounded-lg border border-border-subtle bg-canvas/70 px-2.5 py-1">
            Crates: <strong className="text-ink">{graphStats.crate_root_count}</strong>
          </span>
          <span className="rounded-lg border border-border-subtle bg-canvas/70 px-2.5 py-1">
            Graph nodes:{" "}
            <strong className="text-ink">
              {graphStats.node_count.toLocaleString()}
            </strong>
          </span>
          <span className="rounded-lg border border-border-subtle bg-canvas/70 px-2.5 py-1">
            Resolved edges:{" "}
            <strong className="text-ink">
              {graphStats.edge_count.toLocaleString()}
            </strong>
          </span>
          <span className="rounded-lg border border-border-subtle bg-canvas/70 px-2.5 py-1">
            Skipped:{" "}
            <strong className="text-ink">{graphStats.skipped_change_count}</strong>
          </span>
        </div>
      </div>

      {insights.length === 0 ? (
        <p className="text-xs text-ink-muted">
          No additional insights were generated for this snapshot.
        </p>
      ) : (
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {insights.map((insight) => {
            const style = TONE_STYLE[insight.tone];
            const Icon = style.Icon;
            return (
              <div
                key={insight.id}
                className={cn(
                  "flex items-start gap-3 rounded-xl border p-3.5 transition-colors",
                  style.border,
                )}
              >
                <span
                  className={cn(
                    "mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-lg",
                    style.iconWrap,
                  )}
                >
                  <Icon className="h-3.5 w-3.5" />
                </span>
                <div className="min-w-0 space-y-1">
                  <p className="text-xs font-semibold text-ink">
                    {insight.title}
                  </p>
                  <p className="text-[11px] leading-relaxed text-ink-muted">
                    {insight.description}
                  </p>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}