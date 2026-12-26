import { Loader2, WifiOff } from "lucide-react";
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
          "inline-flex items-center gap-1.5 rounded-full border border-border-subtle bg-surface px-2.5 py-1 text-xs font-medium text-ink-muted",
          className,
        )}
        title="Checking GET /health"
      >
        <Loader2 className="h-3 w-3 animate-spin text-ink-subtle" />
        <span>{compact ? "…" : "Checking…"}</span>
      </span>
    );
  }

  if (isError || !data) {
    return (
      <span
        className={cn(
          "inline-flex items-center gap-1.5 rounded-full border border-red-200 bg-red-50 px-2.5 py-1 text-xs font-medium text-red-700",
          className,
        )}
        title="Start backend with: cargo run --bin changelens-server"
      >
        <WifiOff className="h-3 w-3 text-red-600" />
        <span>{compact ? "Offline" : "API Offline"}</span>
      </span>
    );
  }

  return (
    <span
      className={cn(
        "inline-flex items-center gap-1.5 rounded-full border border-emerald-200 bg-emerald-50 px-2.5 py-1 text-xs font-medium text-emerald-700",
        className,
      )}
      title={`GET /health → ${data.status} (v${data.version})`}
    >
      <span className="h-2 w-2 rounded-full bg-emerald-500" />
      <span className="font-mono">
        {compact ? `v${data.version}` : `Online · v${data.version}`}
      </span>
    </span>
  );
}
