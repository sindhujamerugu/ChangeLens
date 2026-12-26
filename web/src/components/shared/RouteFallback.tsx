import { Loader2 } from "lucide-react";

export function RouteFallback() {
  return (
    <div
      className="surface-card flex min-h-[240px] flex-col items-center justify-center gap-3 rounded-2xl p-8 text-center"
      role="status"
      aria-live="polite"
    >
      <Loader2 className="h-5 w-5 animate-spin text-cyan-accent" />
      <p className="text-xs font-medium text-ink-muted">Loading view…</p>
    </div>
  );
}
