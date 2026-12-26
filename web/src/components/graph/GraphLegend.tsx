import { ArrowLeft, ArrowRight } from "lucide-react";

interface GraphLegendProps {
  direction?: "LR" | "RL";
}

export function GraphLegend({ direction = "RL" }: GraphLegendProps) {
  const items = [
    { label: "Changed", swatch: "h-2.5 w-2.5 rounded-full bg-cyan-accent" },
    { label: "Direct (1h)", swatch: "h-2.5 w-2.5 rounded-full bg-orange-accent" },
    { label: "Indirect (2h+)", swatch: "h-2.5 w-2.5 rounded-full bg-violet-accent" },
    { label: "Entry", swatch: "h-2.5 w-2.5 rounded-full bg-emerald-accent" },
    {
      label: "Test",
      swatch:
        "h-2.5 w-2.5 rounded-sm border border-dashed border-blue-accent bg-blue-accent/20",
    },
    { label: "Unchanged", swatch: "h-2.5 w-2.5 rounded-full bg-slate-accent" },
    {
      label: "Isolated",
      swatch:
        "h-2.5 w-2.5 rounded-sm border border-dashed border-cyan-accent/70 bg-cyan-accent/15",
    },
    {
      label: "Multi-target sink",
      swatch:
        "h-2.5 w-2.5 rounded-sm border border-dashed border-violet-accent bg-violet-accent/20",
    },
    {
      label: "Unresolved",
      swatch:
        "h-2.5 w-2.5 rounded-sm border border-dashed border-amber-accent bg-amber-accent/15",
    },
  ];

  return (
    <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 border-t border-border-subtle bg-canvas/85 px-3.5 py-2 text-[10.5px] text-ink-muted">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        {items.map((item) => (
          <span key={item.label} className="inline-flex items-center gap-1.5">
            <span className={item.swatch} />
            <span>{item.label}</span>
          </span>
        ))}
      </div>

      <div className="flex flex-wrap items-center gap-2 font-mono text-[9.5px] text-ink-secondary">
        {direction === "RL" ? (
          <>
            <span className="inline-flex items-center gap-1 rounded border border-border-subtle bg-surface/80 px-1.5 py-0.5">
              <span>Change → Impact</span>
              <ArrowRight className="h-2.5 w-2.5 text-cyan-accent" />
            </span>
            <span className="inline-flex items-center gap-1 rounded border border-border-subtle bg-surface/80 px-1.5 py-0.5">
              <ArrowLeft className="h-2.5 w-2.5 text-violet-accent" />
              <span>Arrows: Caller → callee</span>
            </span>
          </>
        ) : (
          <span className="inline-flex items-center gap-1 rounded border border-border-subtle bg-surface/80 px-1.5 py-0.5">
            <span>Caller → callee</span>
            <ArrowRight className="h-2.5 w-2.5 text-cyan-accent" />
          </span>
        )}
      </div>
    </div>
  );
}