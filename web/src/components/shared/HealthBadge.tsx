import { Loader2, Radio, WifiOff } from "lucide-react";
import { useHealth } from "@/hooks/useHealth";
import { cn } from "@/lib/utils";

interface HealthBadgeProps {
  compact?: boolean;
  className?: string;
}

export function HealthBadge({ compact = false, className }: HealthBadgeProps) {
  const { data, isLoading, isError } = useHealth();

  if (isLoading) {
    return (
      <span
        className={cn(
          "inline-flex items-center gap-2 rounded-full border border-border-subtle bg-surface-elevated/80 px-3 py-1 text-xs font-medium text-ink-muted",
          className,
        )}
        title="Checking GET /health"
      >
        <Loader2 className="h-3.5 w-3.5 animate-spin text-cyan-accent" />
        <span>{compact ? "Checking…" : "Checking API…"}</span>
      </span>
    );
  }

  if (isError || !data) {
    return (
      <span
        className={cn(
          "inline-flex items-center gap-2 rounded-full border border-rose-accent/30 bg-rose-accent/10 px-3 py-1 text-xs font-medium text-rose-300",
          className,
        )}
        title="Start backend with: cargo run --bin changelens-server"
      >
        <WifiOff className="h-3.5 w-3.5 text-rose-accent" />
        <span>{compact ? "Offline" : "API Offline"}</span>
      </span>
    );
  }

  return (
    <span
      className={cn(
        "inline-flex items-center gap-2 rounded-full border border-emerald-accent/30 bg-emerald-accent/10 px-3 py-1 text-xs font-medium text-emerald-300",
        className,
      )}
      title={`GET /health → ${data.status} (v${data.version})`}
    >
      <span className="relative flex h-2 w-2">
        <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-accent opacity-60" />
        <span className="relative inline-flex h-2 w-2 rounded-full bg-emerald-accent" />
      </span>
      <Radio className="hidden h-3 w-3 text-emerald-accent sm:inline" />
      <span className="font-mono">
        {compact ? `v${data.version}` : `API Online · v${data.version}`}
      </span>
    </span>
  );
}
