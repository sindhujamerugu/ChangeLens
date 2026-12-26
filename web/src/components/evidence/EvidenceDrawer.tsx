import { AlertTriangle, Info, X } from "lucide-react";
import { useEffect } from "react";
import { DependencyPathView } from "@/components/evidence/DependencyPathView";
import {
  CallSiteCoord,
  EvidenceCoord,
} from "@/components/evidence/EvidenceCoord";
import { SymbolIdentityPanel } from "@/components/evidence/SymbolIdentityPanel";
import type { SelectedEvidence } from "@/types/evidence";
import { getSymbolIdentityKey, cn } from "@/lib/utils";

interface EvidenceDrawerContentProps {
  evidence: SelectedEvidence;
}

export function EvidenceDrawerContent({
  evidence,
}: EvidenceDrawerContentProps) {
  switch (evidence.kind) {
    case "impacted": {
      const { item, relationship } = evidence;
      return (
        <div className="space-y-5">
          <div className="flex flex-wrap items-center gap-2">
            <span
              className={cn(
                "rounded-md border px-2 py-0.5 text-xs font-medium",
                relationship === "direct"
                  ? "border-cyan-accent/35 bg-cyan-accent/10 text-sky-800"
                  : "border-blue-accent/35 bg-blue-accent/10 text-blue-800",
              )}
            >
              {relationship === "direct"
                ? "Direct Impact (1 hop)"
                : `Indirect Impact (${item.hop_distance} hops)`}
            </span>
            <EvidenceCoord
              file={item.symbol.file}
              startLine={item.start_line}
              endLine={item.end_line}
            />
          </div>

          <SymbolIdentityPanel symbol={item.symbol} title="Impacted Function" />

          <DependencyPathView
            steps={item.path_to_changed}
            hopDistance={item.hop_distance}
          />
        </div>
      );
    }

    case "matched": {
      const { item } = evidence;
      return (
        <div className="space-y-5">
          <div className="flex flex-wrap items-center gap-2">
            <span
              className={cn(
                "rounded-md border px-2 py-0.5 text-xs font-medium",
                item.match_status === "Confirmed"
                  ? "border-emerald-accent/35 bg-emerald-accent/10 text-emerald-800"
                  : item.match_status === "Probable"
                    ? "border-cyan-accent/35 bg-cyan-accent/10 text-sky-800"
                    : item.match_status === "Ambiguous"
                      ? "border-amber-accent/35 bg-amber-accent/10 text-amber-800"
                      : "border-slate-accent/35 bg-slate-accent/15 text-ink-muted",
              )}
            >
              {item.match_status}
            </span>
            <span className="rounded-md border border-border-subtle bg-surface-elevated px-2 py-0.5 text-xs text-ink-secondary">
              Ownership: {item.ownership}
            </span>
            <EvidenceCoord
              file={item.file}
              startLine={item.start_line}
              endLine={item.end_line}
            />
          </div>

          {item.matched_symbol ? (
            <SymbolIdentityPanel
              symbol={item.matched_symbol}
              title="Matched Target Symbol"
            />
          ) : (
            <div className="rounded-xl border border-amber-accent/30 bg-amber-accent/10 p-4 text-xs text-amber-900">
              No single symbol was uniquely matched for{" "}
              <code className="font-mono font-semibold">{item.fn_name}</code>.
            </div>
          )}

          {item.candidates.length > 0 && (
            <div className="space-y-2.5">
              <h4 className="text-xs font-semibold uppercase tracking-wider text-ink-subtle">
                Candidate Symbols ({item.candidates.length})
              </h4>
              {item.candidates.map((cand) => (
                <SymbolIdentityPanel
                  key={getSymbolIdentityKey(cand)}
                  symbol={cand}
                  title="Candidate"
                  compact
                />
              ))}
            </div>
          )}
        </div>
      );
    }

    case "unresolved": {
      const { item } = evidence;
      const target =
        item.path_prefix.length > 0
          ? `${item.path_prefix.join("::")}::${item.callee_name}`
          : item.callee_name;
      return (
        <div className="space-y-5">
          <div className="rounded-xl border border-amber-accent/35 bg-amber-accent/10 p-4">
            <div className="flex items-start gap-2.5">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-accent" />
              <div className="space-y-1 text-xs text-amber-900">
                <p className="font-semibold">
                  Unresolved Call — Not Propagated as Impact
                </p>
                <p className="opacity-85">
                  Target{" "}
                  <code className="rounded bg-zinc-900/5 px-1 font-mono">
                    {target || "(complex expression)"}
                  </code>{" "}
                  could not be conservatively resolved and was excluded from BFS
                  impact traversal and dependency fan-out.
                </p>
              </div>
            </div>
          </div>

          <div className="grid grid-cols-2 gap-3 text-xs">
            <div className="rounded-xl border border-border-subtle bg-canvas/70 p-3">
              <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                Reason
              </div>
              <div className="mt-1 font-mono font-semibold text-amber-700">
                {item.reason}
              </div>
            </div>
            <div className="rounded-xl border border-border-subtle bg-canvas/70 p-3">
              <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                Call Kind
              </div>
              <div className="mt-1 font-mono font-semibold text-ink">
                {item.call_kind}
              </div>
            </div>
          </div>

          <div className="space-y-1.5">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
              Call-Site Location
            </div>
            <CallSiteCoord callSite={item.call_site} />
            <p className="text-[11px] text-ink-subtle">
              End position: line {item.call_site.end_line}, col{" "}
              {item.call_site.end_col}
            </p>
          </div>

          <SymbolIdentityPanel symbol={item.caller} title="Caller Symbol" />

          {item.candidates.length > 0 && (
            <div className="space-y-2.5">
              <h4 className="text-xs font-semibold uppercase tracking-wider text-ink-subtle">
                Candidate Symbols ({item.candidates.length})
              </h4>
              {item.candidates.map((cand) => (
                <SymbolIdentityPanel
                  key={getSymbolIdentityKey(cand)}
                  symbol={cand}
                  title="Candidate"
                  compact
                />
              ))}
            </div>
          )}
        </div>
      );
    }

    case "skipped": {
      const { item } = evidence;
      return (
        <div className="space-y-5">
          <div className="flex flex-wrap items-center gap-2">
            <span className="rounded-md border border-slate-accent/35 bg-slate-accent/15 px-2 py-0.5 font-mono text-xs text-ink-secondary">
              {item.reason}
            </span>
            <span className="rounded-md border border-border-subtle bg-canvas px-2 py-0.5 text-xs text-ink-muted">
              Side: {item.side}
            </span>
            <EvidenceCoord file={item.file} />
          </div>

          <div className="rounded-xl border border-border-subtle bg-canvas/70 p-4 text-xs text-ink-secondary">
            <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
              Function Name
            </div>
            <div className="mt-1 font-mono text-sm font-semibold text-ink">
              {item.fn_name}
            </div>
            <p className="mt-2 leading-relaxed text-ink-muted">
              This changed-function reference could not be mapped to a single
              target-snapshot graph node and was excluded from fan-out and depth
              measurement.
            </p>
          </div>

          {item.candidates.length > 0 && (
            <div className="space-y-2.5">
              <h4 className="text-xs font-semibold uppercase tracking-wider text-ink-subtle">
                Candidate Symbols ({item.candidates.length})
              </h4>
              {item.candidates.map((cand) => (
                <SymbolIdentityPanel
                  key={getSymbolIdentityKey(cand)}
                  symbol={cand}
                  title="Candidate"
                  compact
                />
              ))}
            </div>
          )}
        </div>
      );
    }

    case "diagnostic": {
      const { item } = evidence;
      return (
        <div className="space-y-4">
          <div className="rounded-xl border border-border-subtle bg-canvas/70 p-4 text-xs space-y-2.5">
            <div>
              <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                Declared Module
              </div>
              <div className="mt-1 font-mono text-sm font-semibold text-ink">
                mod {item.declared_name};
              </div>
            </div>
            <div>
              <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                Status
              </div>
              <div className="mt-1 font-mono text-amber-700">{item.status}</div>
            </div>
            <div>
              <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                Declaring File
              </div>
              <div className="mt-1">
                <EvidenceCoord file={item.declaring_file} />
              </div>
            </div>
            <div>
              <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                Crate Root
              </div>
              <div className="mt-1 font-mono text-ink-secondary">
                {item.crate_root_file}
              </div>
            </div>
            <div>
              <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                Candidate File Paths
              </div>
              <ul className="mt-1 space-y-1 font-mono text-ink-secondary">
                {item.candidate_paths.map((p) => (
                  <li key={p}>{p}</li>
                ))}
              </ul>
            </div>
          </div>
        </div>
      );
    }
  }
}

interface EvidenceDrawerProps {
  evidence: SelectedEvidence | null;
  onClose: () => void;
}

export function EvidenceDrawer({ evidence, onClose }: EvidenceDrawerProps) {
  useEffect(() => {
    if (!evidence) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [evidence, onClose]);

  if (!evidence) {
    return null;
  }

  const heading =
    evidence.kind === "impacted"
      ? "Impact Evidence"
      : evidence.kind === "matched"
        ? "Matched Function Evidence"
        : evidence.kind === "unresolved"
          ? "Unresolved Call Evidence"
          : evidence.kind === "skipped"
            ? "Skipped Change Evidence"
            : "Module Diagnostic Evidence";

  return (
    <div
      className="fixed inset-0 z-50 flex justify-end"
      role="dialog"
      aria-modal="true"
      aria-label={heading}
    >
      <div
        className="fixed inset-0 bg-zinc-900/5 backdrop-blur-xs"
        onClick={onClose}
        aria-hidden="true"
      />

      <aside className="relative z-10 flex h-full w-full max-w-lg flex-col border-l border-border-strong bg-surface/98 shadow-2xl backdrop-blur-xl">
        <div className="flex h-16 shrink-0 items-center justify-between border-b border-border-subtle px-5">
          <div>
            <h3 className="text-sm font-semibold text-ink">{heading}</h3>
            <p className="text-[11px] text-ink-subtle">
              Exact backend-reported evidence · Esc to close
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-border-subtle p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-ink"
            aria-label="Close evidence drawer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-5">
          <EvidenceDrawerContent evidence={evidence} />

          <div className="mt-6 flex items-start gap-2 rounded-xl border border-border-subtle bg-canvas/55 p-3 text-[11px] text-ink-subtle">
            <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" />
            <span>
              Raw source code snippets are not returned by the current backend
              API. Coordinates link to committed Git tree positions only.
            </span>
          </div>
        </div>
      </aside>
    </div>
  );
}
