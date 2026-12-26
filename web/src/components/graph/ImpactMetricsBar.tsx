import {
  AlertTriangle,
  GitBranch,
  GitCommitHorizontal,
  Zap,
} from "lucide-react";
import { cn } from "@/lib/utils";

interface ImpactMetricsBarProps {
  changedCount: number;
  totalChangedFunctions: number;
  directCount: number;
  indirectCount: number;
  unresolvedCount: number;
  onSelectUnresolved: () => void;
  onSelectChanged?: () => void;
}

export function ImpactMetricsBar({
  changedCount,
  totalChangedFunctions,
  directCount,
  indirectCount,
  unresolvedCount,
  onSelectUnresolved,
  onSelectChanged,
}: ImpactMetricsBarProps) {
  const cards = [
    {
      id: "changed",
      label: "Changed Functions",
      value: changedCount,
      sub:
        totalChangedFunctions !== changedCount
          ? `${totalChangedFunctions.toLocaleString()} detected · ${changedCount.toLocaleString()} matched`
          : "Matched in target snapshot",
      accent:
        "from-cyan-50/90 via-white to-white border-cyan-200/90 hover:border-cyan-400",
      iconWrap: "border-cyan-200 bg-cyan-100/70 text-cyan-800",
      valueClass: "text-cyan-900",
      dot: "bg-cyan-600",
      Icon: GitCommitHorizontal,
      onClick: onSelectChanged,
    },
    {
      id: "direct",
      label: "Direct Impact",
      value: directCount,
      sub: "1 hop · resolved callers",
      accent:
        "from-orange-50/90 via-white to-white border-orange-200/90 hover:border-orange-400",
      iconWrap: "border-orange-200 bg-orange-100/70 text-orange-800",
      valueClass: "text-orange-900",
      dot: "bg-orange-500",
      Icon: Zap,
    },
    {
      id: "indirect",
      label: "Indirect Impact",
      value: indirectCount,
      sub: "2+ hops · transitive callers",
      accent:
        "from-indigo-50/90 via-white to-white border-indigo-200/90 hover:border-indigo-400",
      iconWrap: "border-indigo-200 bg-indigo-100/70 text-indigo-800",
      valueClass: "text-indigo-900",
      dot: "bg-indigo-600",
      Icon: GitBranch,
    },
    {
      id: "unresolved",
      label: "Unresolved Calls",
      value: unresolvedCount,
      sub:
        unresolvedCount > 0
          ? "Not traversed · click to inspect"
          : "None reported in target snapshot",
      accent:
        unresolvedCount > 0
          ? "from-amber-50/90 via-white to-white border-amber-200/90 hover:border-amber-400"
          : "from-slate-50 via-white to-white border-border-subtle hover:border-border-strong",
      iconWrap:
        unresolvedCount > 0
          ? "border-amber-200 bg-amber-100/70 text-amber-800"
          : "border-border-subtle bg-white text-ink-muted",
      valueClass: unresolvedCount > 0 ? "text-amber-900" : "text-ink-secondary",
      dot: unresolvedCount > 0 ? "bg-amber-500" : "bg-slate-400",
      Icon: AlertTriangle,
      onClick: onSelectUnresolved,
    },
  ] as const;

  return (
    <section
      aria-label="Impact summary metrics"
      className="grid grid-cols-2 gap-3 lg:grid-cols-4"
    >
      {cards.map((card) => {
        const Icon = card.Icon;
        const clickable = Boolean("onClick" in card && card.onClick);
        const content = (
          <>
            <div className="flex items-start justify-between gap-2">
              <div className="flex items-center gap-1.5 text-[11px] font-medium text-ink-muted">
                <span className={cn("h-1.5 w-1.5 rounded-full", card.dot)} />
                <span>{card.label}</span>
              </div>
              <span
                className={cn(
                  "flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border",
                  card.iconWrap,
                )}
              >
                <Icon className="h-3.5 w-3.5" />
              </span>
            </div>
            <div
              className={cn(
                "mt-2 font-mono text-2xl font-bold tracking-tight sm:text-[28px]",
                card.valueClass,
              )}
            >
              {card.value.toLocaleString()}
            </div>
            <p className="mt-1 truncate text-[11px] text-ink-subtle" title={card.sub}>
              {card.sub}
            </p>
          </>
        );

        const classes = cn(
          "relative overflow-hidden rounded-2xl border bg-gradient-to-br bg-surface/90 p-4 text-left transition-all duration-150",
          card.accent,
          clickable && "cursor-pointer hover:-translate-y-0.5",
        );

        if ("onClick" in card && card.onClick) {
          return (
            <button
              key={card.id}
              type="button"
              onClick={card.onClick}
              className={classes}
            >
              {content}
            </button>
          );
        }

        return (
          <div key={card.id} className={classes}>
            {content}
          </div>
        );
      })}
    </section>
  );
}