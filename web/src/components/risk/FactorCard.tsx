import { AlertTriangle, CheckCircle2, HelpCircle, ShieldCheck } from "lucide-react";
import { DependencyPathView } from "@/components/evidence/DependencyPathView";
import { SymbolIdentityPanel } from "@/components/evidence/SymbolIdentityPanel";
import { cn } from "@/lib/utils";
import type { RiskFactorDto } from "@/types/api";

interface FactorMeta {
  title: string;
  measures: string;
  limitation: string;
}

const FACTOR_META: Record<string, FactorMeta> = {
  DependencyFanOut: {
    title: "Dependency Fan-Out",
    measures:
      "Unique resolved direct and indirect callers impacted by matched changed functions (capped at 10 unique callers = 100).",
    limitation:
      "Counts verified resolved call edges only. Unresolved calls and skipped changes are excluded and never converted into fan-out.",
  },
  ImpactDepth: {
    title: "Impact Depth",
    measures:
      "Longest shortest-path hop distance from any impacted caller to a matched changed function (capped at 5 hops = 100).",
    limitation:
      "Derived solely from resolved BFS paths. Chains passing through unresolved calls are not measured.",
  },
  CodeChurn: {
    title: "Code Churn",
    measures:
      "Maximum distinct-commit count touching any changed target-side Rust file within the committed history window (capped at 20 commits = 100).",
    limitation:
      "File-level metric only — does not track individual function history. Partial or truncated history is excluded from scoring.",
  },
  TestProtection: {
    title: "Test Protection (Heuristic)",
    measures:
      "Static presence of inline #[cfg(test)]/test items in changed files and identifier-token association with committed tests/**/*.rs files.",
    limitation:
      "Static presence heuristic only — does NOT execute tests, prove they pass, or measure code coverage.",
  },
};

function statusBadgeTone(status: RiskFactorDto["status"]): string {
  switch (status) {
    case "Available":
      return "border-emerald-accent/35 bg-emerald-accent/10 text-emerald-700";
    case "Partial":
      return "border-amber-accent/35 bg-amber-accent/10 text-amber-800";
    case "Unavailable":
    default:
      return "border-slate-accent/35 bg-slate-accent/15 text-ink-muted";
  }
}

export function FactorCard({ factor }: { factor: RiskFactorDto }) {
  const meta = FACTOR_META[factor.kind] ?? {
    title: factor.kind,
    measures: "Scoring factor reported by backend risk assessment.",
    limitation: "Refer to backend explanation and evidence below.",
  };

  const StatusIcon =
    factor.status === "Available"
      ? CheckCircle2
      : factor.status === "Partial"
        ? AlertTriangle
        : HelpCircle;

  return (
    <article className="surface-card card-interactive flex flex-col gap-4 rounded-2xl p-5">
      {/* Header */}
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="text-sm font-semibold text-ink">{meta.title}</h3>
            <span
              className={cn(
                "rounded border px-1.5 py-0.5 text-[10px] font-medium",
                factor.nature === "MeasuredFact"
                  ? "border-blue-accent/35 bg-blue-accent/10 text-blue-800"
                  : "border-violet-accent/35 bg-violet-accent/10 text-indigo-800",
              )}
            >
              {factor.nature}
            </span>
          </div>
          <p className="text-xs leading-relaxed text-ink-muted">
            {meta.measures}
          </p>
        </div>

        <span
          className={cn(
            "inline-flex shrink-0 items-center gap-1.5 rounded-md border px-2 py-0.5 text-xs font-medium",
            statusBadgeTone(factor.status),
          )}
        >
          <StatusIcon className="h-3.5 w-3.5" />
          {factor.status}
        </span>
      </div>

      {/* Numeric metrics */}
      <div className="grid grid-cols-3 gap-2.5 text-xs">
        <div className="rounded-xl border border-border-subtle bg-canvas/70 p-3">
          <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
            Base Weight
          </div>
          <div className="mt-1 font-mono text-sm font-semibold text-ink">
            {factor.base_weight}
          </div>
        </div>
        <div className="rounded-xl border border-border-subtle bg-canvas/70 p-3">
          <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
            Normalized
          </div>
          <div className="mt-1 font-mono text-sm font-semibold text-ink">
            {factor.normalized_score === null
              ? "N/A"
              : `${factor.normalized_score}/100`}
          </div>
        </div>
        <div className="rounded-xl border border-border-subtle bg-canvas/70 p-3">
          <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
            Contribution
          </div>
          <div className="mt-1 font-mono text-sm font-semibold text-ink">
            {factor.weighted_contribution === null
              ? "N/A"
              : factor.weighted_contribution}
          </div>
        </div>
      </div>

      {/* Backend explanation */}
      <div className="rounded-xl border border-border-subtle bg-canvas/55 px-3.5 py-2.5 text-xs leading-relaxed text-ink-secondary">
        {factor.explanation}
      </div>

      {/* Typed evidence */}
      {factor.evidence.length > 0 && (
        <div className="space-y-2.5">
          <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
            Supporting Evidence
          </div>

          {factor.evidence.map((ev, idx) => {
            switch (ev.type) {
              case "FanOut":
                return (
                  <div
                    key={`fanout-${idx}`}
                    className="grid grid-cols-3 gap-2 rounded-xl border border-border-subtle bg-canvas/70 p-3 text-xs"
                  >
                    <div>
                      <div className="text-[10px] text-ink-subtle">Unique</div>
                      <div className="font-mono font-semibold text-ink">
                        {ev.unique_impacted_count}
                      </div>
                    </div>
                    <div>
                      <div className="text-[10px] text-ink-subtle">Direct</div>
                      <div className="font-mono font-semibold text-sky-700">
                        {ev.direct_impacted_count}
                      </div>
                    </div>
                    <div>
                      <div className="text-[10px] text-ink-subtle">Indirect</div>
                      <div className="font-mono font-semibold text-blue-700">
                        {ev.indirect_impacted_count}
                      </div>
                    </div>
                  </div>
                );

              case "Depth":
                return (
                  <div
                    key={`depth-${idx}`}
                    className="space-y-3 rounded-xl border border-border-subtle bg-canvas/70 p-3 text-xs"
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-ink-subtle">Max Impact Depth</span>
                      <span className="font-mono font-semibold text-ink">
                        {ev.max_impact_depth}
                      </span>
                    </div>
                    {ev.witness_caller && (
                      <SymbolIdentityPanel
                        symbol={ev.witness_caller}
                        title="Depth Witness Caller"
                        compact
                      />
                    )}
                    {ev.witness_path.length > 0 && (
                      <DependencyPathView
                        steps={ev.witness_path}
                        hopDistance={ev.max_impact_depth}
                      />
                    )}
                  </div>
                );

              case "FileChurn":
                return (
                  <div
                    key={`churn-${ev.file}-${idx}`}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border-subtle bg-canvas/70 px-3 py-2 text-xs"
                  >
                    <span className="break-all font-mono text-ink">
                      {ev.file}
                    </span>
                    <div className="flex flex-wrap items-center gap-2 font-mono text-[11px] text-ink-muted">
                      <span className="text-ink">
                        {ev.distinct_commit_count} commit(s)
                      </span>
                      <span>{ev.window_days}d</span>
                      <span>{ev.commits_inspected} inspected</span>
                      {ev.truncated && (
                        <span className="text-amber-700">truncated</span>
                      )}
                      <span
                        className={cn(
                          "rounded border px-1.5 py-0.5 text-[10px]",
                          ev.churn_status === "Complete"
                            ? "border-emerald-accent/30 bg-emerald-accent/10 text-emerald-700"
                            : "border-amber-accent/30 bg-amber-accent/10 text-amber-800",
                        )}
                      >
                        {ev.churn_status}
                      </span>
                    </div>
                  </div>
                );

              case "TestProtection":
                return (
                  <div
                    key={`test-${idx}`}
                    className="space-y-2.5 rounded-xl border border-border-subtle bg-canvas/70 p-3 text-xs"
                  >
                    <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                      <div>
                        <div className="text-[10px] text-ink-subtle">
                          Inline Tests
                        </div>
                        <div className="font-mono font-semibold text-ink">
                          {ev.has_inline_tests ? "Detected" : "Not detected"}
                        </div>
                      </div>
                      <div>
                        <div className="text-[10px] text-ink-subtle">
                          Repo Has Tests
                        </div>
                        <div className="font-mono font-semibold text-ink">
                          {ev.repo_has_tests ? "Yes" : "No detectable tests"}
                        </div>
                      </div>
                      <div className="col-span-2 sm:col-span-1">
                        <div className="text-[10px] text-ink-subtle">
                          Integration Matches
                        </div>
                        <div className="font-mono font-semibold text-ink">
                          {ev.associated_integration_test_files.length}
                        </div>
                      </div>
                    </div>

                    {ev.associated_integration_test_files.length > 0 && (
                      <ul className="space-y-1 border-t border-border-subtle pt-2 font-mono text-[11px] text-emerald-800">
                        {ev.associated_integration_test_files.map((f) => (
                          <li key={f} className="break-all">
                            {f}
                          </li>
                        ))}
                      </ul>
                    )}

                    <div className="flex items-start gap-2 rounded-lg border border-violet-accent/25 bg-violet-accent/5 px-2.5 py-2 text-[11px] text-indigo-900">
                      <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-violet-accent" />
                      <span>{ev.disclaimer}</span>
                    </div>
                  </div>
                );

              case "Unavailable":
                return (
                  <div
                    key={`unavail-${idx}`}
                    className="rounded-xl border border-dashed border-slate-accent/45 bg-slate-accent/10 px-3 py-2.5 text-xs text-ink-muted"
                  >
                    Unavailable: {ev.reason}
                  </div>
                );
            }
          })}
        </div>
      )}

      {/* Limitation footer */}
      <p className="mt-auto border-t border-border-subtle pt-2.5 text-[11px] leading-relaxed text-ink-subtle">
        <strong className="text-ink-muted">Limitation:</strong>{" "}
        {meta.limitation}
      </p>
    </article>
  );
}
