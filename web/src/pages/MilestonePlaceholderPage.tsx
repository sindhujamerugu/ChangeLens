import { Layers } from "lucide-react";
import { Link } from "react-router-dom";

interface MilestonePlaceholderPageProps {
  title: string;
  milestone: string;
  description: string;
}

export function MilestonePlaceholderPage({
  title,
  milestone,
  description,
}: MilestonePlaceholderPageProps) {
  return (
    <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
      <div className="inline-flex items-center gap-2 rounded-full border border-cyan-accent/30 bg-cyan-accent/10 px-3 py-1 text-xs font-medium text-cyan-200">
        <Layers className="h-3.5 w-3.5 text-cyan-accent" />
        <span>Scheduled for {milestone}</span>
      </div>

      <div className="max-w-xl space-y-2">
        <h2 className="text-xl font-semibold text-ink">{title}</h2>
        <p className="text-sm leading-relaxed text-ink-muted">{description}</p>
      </div>

      <Link
        to="/"
        className="inline-flex items-center rounded-xl border border-border-strong bg-surface-elevated/70 px-4 py-2 text-xs font-medium text-ink-secondary transition-colors hover:border-violet-accent/40 hover:text-ink"
      >
        Back to Dashboard
      </Link>
    </div>
  );
}
