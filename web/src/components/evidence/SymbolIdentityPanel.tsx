import { Box, Fingerprint, FolderTree } from "lucide-react";
import { getSymbolIdentityKey, cn } from "@/lib/utils";
import type { SymbolIdDto } from "@/types/api";

interface SymbolIdentityPanelProps {
  symbol: SymbolIdDto;
  title?: string;
  compact?: boolean;
  className?: string;
}

function confidenceTone(conf: SymbolIdDto["crate_confidence"]): string {
  switch (conf) {
    case "Conventional":
      return "border-emerald-accent/30 bg-emerald-accent/10 text-emerald-300";
    case "Heuristic":
      return "border-amber-accent/30 bg-amber-accent/10 text-amber-200";
    case "Unowned":
    default:
      return "border-slate-accent/35 bg-slate-accent/15 text-ink-muted";
  }
}

export function SymbolIdentityPanel({
  symbol,
  title = "Symbol Identity",
  compact = false,
  className,
}: SymbolIdentityPanelProps) {
  const identityKey = getSymbolIdentityKey(symbol);

  return (
    <div
      className={cn(
        "rounded-xl border border-border-subtle bg-canvas/70",
        compact ? "p-3" : "p-4",
        className,
      )}
    >
      <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
          <Fingerprint className="h-3.5 w-3.5 text-violet-accent" />
          <span>{title}</span>
        </div>
        <span
          className={cn(
            "rounded border px-1.5 py-0.5 text-[10px] font-medium",
            confidenceTone(symbol.crate_confidence),
          )}
        >
          {symbol.crate_confidence}
        </span>
      </div>

      <p className="break-all font-mono text-xs font-semibold text-ink">
        {symbol.display}
      </p>

      <dl className="mt-3 grid grid-cols-1 gap-2 text-xs sm:grid-cols-2">
        <div>
          <dt className="text-[10px] uppercase tracking-wider text-ink-subtle">
            File
          </dt>
          <dd className="break-all font-mono text-ink-secondary">
            {symbol.file}
          </dd>
        </div>
        <div>
          <dt className="text-[10px] uppercase tracking-wider text-ink-subtle">
            Function / Def Index
          </dt>
          <dd className="font-mono text-ink-secondary">
            {symbol.fn_name}{" "}
            <span className="text-ink-subtle">(#{symbol.fn_def_index})</span>
          </dd>
        </div>
        <div>
          <dt className="flex items-center gap-1 text-[10px] uppercase tracking-wider text-ink-subtle">
            <FolderTree className="h-3 w-3" />
            Module Path
          </dt>
          <dd className="break-all font-mono text-ink-secondary">
            {symbol.mod_path.length > 0 ? symbol.mod_path.join("::") : "(root)"}
          </dd>
        </div>
        <div>
          <dt className="flex items-center gap-1 text-[10px] uppercase tracking-wider text-ink-subtle">
            <Box className="h-3 w-3" />
            Impl Context
          </dt>
          <dd className="break-all font-mono text-ink-secondary">
            {symbol.impl_context}
          </dd>
        </div>
        <div className="sm:col-span-2">
          <dt className="text-[10px] uppercase tracking-wider text-ink-subtle">
            Crate Root File
          </dt>
          <dd className="break-all font-mono text-ink-secondary">
            {symbol.crate_root_file || "(unowned — no crate root)"}
          </dd>
        </div>
      </dl>

      {!compact && (
        <div className="mt-3 border-t border-border-subtle pt-2.5">
          <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
            Collision-Free Identity Key
          </div>
          <code className="mt-1 block break-all rounded bg-surface px-2 py-1 font-mono text-[10px] text-ink-muted">
            {identityKey}
          </code>
        </div>
      )}
    </div>
  );
}
