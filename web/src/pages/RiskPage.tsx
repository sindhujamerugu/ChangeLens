import {
  Activity,
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  FileCode2,
  GitGraph,
  Info,
} from "lucide-react";
import { Link } from "react-router-dom";
import { CompletenessBar } from "@/components/risk/CompletenessBar";
import { FactorCard } from "@/components/risk/FactorCard";
import { RiskGauge } from "@/components/risk/RiskGauge";
import { AnalysisCoverageBanner } from "@/components/shared/AnalysisCoverageBanner";
import { useWorkspace } from "@/context/WorkspaceContext";
import { dedupeCaveats } from "@/lib/format";

export function RiskPage() {
  const { activeResult } = useWorkspace();

  if (!activeResult) {
    return (
      <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
        <Info className="h-7 w-7 text-amber-accent" />
        <div className="max-w-xl space-y-1.5">
          <h2 className="text-xl font-semibold text-ink">Risk Intelligence</h2>
          <p className="text-sm leading-relaxed text-ink-muted">
            Run a real analysis first to inspect the review-priority score,
            completeness breakdown, factor evidence, and caveats. ChangeLens
            never displays mock risk scores.
          </p>
        </div>
        <Link
          to="/workspace"
          className="cta-gradient inline-flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-semibold text-white"
        >
          Open Workspace
          <ArrowRight className="h-4 w-4" />
        </Link>
      </div>
    );
  }

  const { metadata, graph_stats, risk_assessment } = activeResult;

  if (!risk_assessment) {
    return (
      <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
        <Info className="h-7 w-7 text-ink-muted" />
        <div className="max-w-xl space-y-1.5">
          <h2 className="text-xl font-semibold text-ink">
            Risk Assessment Was Skipped
          </h2>
          <p className="text-sm leading-relaxed text-ink-muted">
            This analysis returned{" "}
            <code className="font-mono text-ink-secondary">
              risk_assessment: null
            </code>{" "}
            because Dependency Graph or Risk Assessment was disabled. Re-run
            from the Workspace with both enabled.
          </p>
        </div>
        <Link
          to="/workspace"
          className="cta-gradient inline-flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-semibold text-white"
        >
          Open Workspace
          <ArrowRight className="h-4 w-4" />
        </Link>
      </div>
    );
  }

  const sf = risk_assessment.summary_facts;
  const caveats = dedupeCaveats(
    activeResult.caveats,
    risk_assessment.caveats,
  );
  const unresolvedCount = sf.unresolved_call_count;
  const zeroResolvedImpacts =
    graph_stats !== null &&
    activeResult.directly_impacted.length === 0 &&
    activeResult.indirectly_impacted.length === 0;

  return (
    <div className="space-y-6">
      {/* Header */}
      <section className="surface-card rounded-2xl p-6">
        <div className="flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
          <div className="min-w-0 space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-lg font-semibold text-ink sm:text-xl">
                Risk Intelligence Report
              </h2>
              <span className="font-mono text-xs text-cyan-300">
                {metadata.base_ref} → {metadata.target_ref}
              </span>
            </div>
            <p className="truncate font-mono text-xs text-ink-muted">
              {metadata.repo_path}
            </p>
            <p className="text-xs text-ink-subtle">
              This is a review-priority heuristic to guide human code review —
              not a probability of bugs, safety score, or code quality rating.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Link
              to="/results"
              className="inline-flex items-center gap-1.5 rounded-xl border border-border-strong bg-surface-elevated/70 px-3 py-2 text-xs font-medium text-ink-secondary hover:text-ink"
            >
              <Activity className="h-3.5 w-3.5 text-blue-accent" />
              Results
            </Link>
            <Link
              to="/explorer"
              className="inline-flex items-center gap-1.5 rounded-xl border border-border-strong bg-surface-elevated/70 px-3 py-2 text-xs font-medium text-ink-secondary hover:text-ink"
            >
              <GitGraph className="h-3.5 w-3.5 text-cyan-accent" />
              Graph
            </Link>
            <Link
              to="/evidence"
              className="inline-flex items-center gap-1.5 rounded-xl border border-border-strong bg-surface-elevated/70 px-3 py-2 text-xs font-medium text-ink-secondary hover:text-ink"
            >
              <FileCode2 className="h-3.5 w-3.5 text-emerald-accent" />
              Evidence
            </Link>
          </div>
        </div>
      </section>

      {/* Analysis coverage banner */}
      <AnalysisCoverageBanner coverage={activeResult.analysis_coverage} />

      {/* Prominent unresolved calls alert — always shown even when risk is Low */}
      {unresolvedCount > 0 && (
        <section
          role="alert"
          className="rounded-2xl border border-amber-accent/45 bg-amber-accent/10 p-5 text-amber-100"
        >
          <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
            <div className="flex items-start gap-3">
              <AlertTriangle className="mt-0.5 h-5 w-5 shrink-0 text-amber-accent" />
              <div className="space-y-1 text-xs leading-relaxed">
                <p className="text-sm font-semibold">
                  {unresolvedCount.toLocaleString()} unresolved call(s) were not
                  traversed as confirmed dependency edges
                </p>
                <p className="opacity-90">
                  {zeroResolvedImpacts ? (
                    <>
                      <strong>
                        Zero resolved impacts does NOT prove no code is
                        affected.
                      </strong>{" "}
                      Even when the review-priority score is{" "}
                      <strong>{risk_assessment.level}</strong>, unresolved calls
                      represent blind spots that static conservative analysis
                      refused to guess.
                    </>
                  ) : (
                    <>
                      Unresolved calls remain outside BFS traversal and are not
                      added to dependency fan-out or impact depth.
                    </>
                  )}
                </p>
              </div>
            </div>
            <Link
              to="/explorer"
              className="shrink-0 rounded-xl border border-amber-accent/45 bg-black/25 px-3.5 py-2 text-xs font-semibold text-amber-100 transition-colors hover:bg-black/40"
            >
              Inspect in Explorer
            </Link>
          </div>
        </section>
      )}

      {/* Gauge + Completeness */}
      <div className="grid gap-5 lg:grid-cols-12">
        <div className="lg:col-span-4">
          <RiskGauge
            score={risk_assessment.score}
            level={risk_assessment.level}
            disclaimer={risk_assessment.disclaimer}
          />
        </div>
        <div className="lg:col-span-8">
          <CompletenessBar
            dataCompletenessPct={risk_assessment.data_completeness_pct}
            factors={risk_assessment.factors}
          />
        </div>
      </div>

      {/* Summary facts */}
      <section className="surface-card rounded-2xl p-5">
        <h3 className="mb-3 text-xs font-semibold uppercase tracking-wider text-ink-subtle">
          Summary Facts
        </h3>
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
          {[
            ["Matched Changed Fn", sf.matched_changed_function_count, "text-violet-200"],
            ["Changed Files", sf.changed_file_count, "text-ink"],
            ["Unique Impacted", sf.unique_impacted_function_count, "text-cyan-300"],
            ["Max Depth", sf.max_impact_depth, "text-blue-300"],
            ["Unresolved Calls", sf.unresolved_call_count, "text-amber-300"],
            ["Skipped Changes", sf.skipped_change_count, "text-ink-secondary"],
          ].map(([label, value, color]) => (
            <div
              key={label as string}
              className="rounded-xl border border-border-subtle bg-canvas/70 p-3"
            >
              <div className="text-[10px] uppercase tracking-wider text-ink-subtle">
                {label}
              </div>
              <div className={`mt-1 font-mono text-xl font-bold ${color}`}>
                {(value as number).toLocaleString()}
              </div>
            </div>
          ))}
        </div>
      </section>

      {/* Four scoring factor cards in canonical backend order */}
      <section className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-semibold text-ink">
            Scoring Factors (4)
          </h3>
          <span className="text-xs text-ink-subtle">
            Only <code className="font-mono text-emerald-300">Available</code>{" "}
            factors contribute to the score; remaining weights re-normalize to
            100.
          </span>
        </div>

        <div className="grid gap-4 lg:grid-cols-2">
          {risk_assessment.factors.map((factor) => (
            <FactorCard key={factor.kind} factor={factor} />
          ))}
        </div>
      </section>

      {/* Deduplicated caveats */}
      {caveats.length > 0 && (
        <section className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-ink">
            <AlertCircle className="h-4 w-4 text-amber-accent" />
            Caveats &amp; Limitations
          </div>
          <ul className="space-y-1.5 text-xs leading-relaxed text-ink-muted">
            {caveats.map((c) => (
              <li key={c} className="flex items-start gap-2">
                <span className="mt-1.5 h-1 w-1 shrink-0 rounded-full bg-amber-accent" />
                <span>{c}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
