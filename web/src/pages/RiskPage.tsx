import {
  Activity,
  AlertCircle,
  AlertTriangle,
  ArrowDownRight,
  ArrowRight,
  ArrowUpRight,
  FileCode2,
  GitGraph,
  HelpCircle,
  History,
  Info,
  Layers,
  ShieldCheck,
  TestTube2,
  Wrench,
} from "lucide-react";
import { Link } from "react-router-dom";
import { CompletenessBar } from "@/components/risk/CompletenessBar";
import { FactorCard } from "@/components/risk/FactorCard";
import { RiskGauge } from "@/components/risk/RiskGauge";
import { AnalysisCoverageBanner } from "@/components/shared/AnalysisCoverageBanner";
import { AnimatedBar } from "@/components/shared/AnimatedBar";
import { AnimatedNumber } from "@/components/shared/AnimatedNumber";
import { useWorkspace } from "@/context/WorkspaceContext";
import {
  confidenceBandTone,
  dedupeCaveats,
  driverDirectionTone,
} from "@/lib/format";
import { cn } from "@/lib/utils";

const DIMENSION_META: Record<
  string,
  {
    label: string;
    icon: typeof Layers;
    iconBg: string;
    barTone: "indigo" | "teal" | "emerald" | "amber" | "orange" | "red";
  }
> = {
  DependencyImpact: {
    label: "Dependency Impact",
    icon: GitGraph,
    iconBg: "bg-violet-100 text-[#7c3aed]",
    barTone: "indigo",
  },
  ChangeComplexity: {
    label: "Change Complexity",
    icon: Wrench,
    iconBg: "bg-orange-100 text-orange-600",
    barTone: "orange",
  },
  TestProtection: {
    label: "Test Protection",
    icon: TestTube2,
    iconBg: "bg-emerald-100 text-emerald-700",
    barTone: "emerald",
  },
  ResolutionQuality: {
    label: "Resolution Quality",
    icon: Layers,
    iconBg: "bg-cyan-100 text-cyan-700",
    barTone: "teal",
  },
};

function scoreToTone(
  score: number | null,
): "emerald" | "amber" | "orange" | "red" | "slate" {
  if (score === null) return "slate";
  if (score < 25) return "emerald";
  if (score < 50) return "amber";
  if (score < 75) return "orange";
  return "red";
}

export function RiskPage() {
  const { activeResult } = useWorkspace();

  if (!activeResult) {
    return (
      <div className="surface-card flex flex-col items-start gap-4 rounded-2xl border-indigo-100 bg-gradient-to-br from-white to-indigo-50/50 p-8">
        <span className="flex h-10 w-10 items-center justify-center rounded-xl bg-violet-100 text-[#7c3aed]">
          <Info className="h-5 w-5" />
        </span>
        <div className="max-w-xl space-y-1.5">
          <h2 className="text-lg font-semibold text-ink">Risk Intelligence</h2>
          <p className="text-sm leading-relaxed text-ink-muted">
            Run a real repository analysis first to inspect overall risk,
            analysis confidence, four risk dimensions, explanations, and
            limitations. ChangeLens never displays mock risk scores.
          </p>
        </div>
        <Link
          to="/workspace"
          className="cta-gradient inline-flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-semibold"
        >
          Analyze Repository
          <ArrowRight className="h-4 w-4" />
        </Link>
      </div>
    );
  }

  const { metadata, graph_stats, risk_assessment } = activeResult;

  if (!risk_assessment) {
    return (
      <div className="surface-card flex flex-col items-start gap-4 rounded-2xl p-8">
        <Info className="h-6 w-6 text-ink-subtle" />
        <div className="max-w-xl space-y-1.5">
          <h2 className="text-lg font-semibold text-ink">
            Risk Assessment Was Skipped
          </h2>
          <p className="text-sm leading-relaxed text-ink-muted">
            This analysis returned{" "}
            <code className="font-mono text-ink-secondary">
              risk_assessment: null
            </code>{" "}
            because Dependency Graph or Risk Assessment was disabled. Re-run
            from Analyze Repo with both enabled.
          </p>
        </div>
        <Link
          to="/workspace"
          className="cta-gradient inline-flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-semibold"
        >
          Analyze Repository
          <ArrowRight className="h-4 w-4" />
        </Link>
      </div>
    );
  }

  const sf = risk_assessment.summary_facts;
  const conf = risk_assessment.confidence ?? null;
  const dimensions = risk_assessment.dimensions ?? [];
  const drivers = risk_assessment.drivers ?? [];
  const hv = risk_assessment.historical_validation ?? null;
  const rm = graph_stats?.resolution_metrics ?? null;
  const caveats = dedupeCaveats(activeResult.caveats, [
    ...risk_assessment.caveats,
    ...(risk_assessment.limitations ?? []),
  ]);
  const unresolvedCount = sf.unresolved_call_count;
  const zeroResolvedImpacts =
    graph_stats !== null &&
    activeResult.directly_impacted.length === 0 &&
    activeResult.indirectly_impacted.length === 0;

  const displayScore =
    risk_assessment.intelligence_score !== undefined
      ? risk_assessment.intelligence_score
      : risk_assessment.score;

  return (
    <div className="space-y-6">
      {/* Header banner */}
      <section className="hero-brand-card relative overflow-hidden rounded-2xl p-6 text-white">
        <div
          aria-hidden="true"
          className="pointer-events-none absolute -right-12 -top-12 h-48 w-48 rounded-full bg-cyan-400/25 blur-3xl"
        />
        <div className="relative z-10 flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
          <div className="min-w-0 space-y-1.5">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-xl font-bold tracking-tight">
                Risk Intelligence Report
              </h2>
              <span className="rounded-md bg-white/15 px-2 py-0.5 font-mono text-[11px] text-indigo-50 ring-1 ring-white/25">
                {metadata.base_ref.slice(0, 7)} →{" "}
                {metadata.target_ref.slice(0, 7)}
              </span>
            </div>
            <p className="truncate font-mono text-xs text-indigo-100/90">
              {metadata.repo_path}
            </p>
            <p className="text-xs text-indigo-100/80">
              Deterministic review-priority heuristic — not a probability of
              bugs, safety score, or code quality rating.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Link
              to="/results"
              className="inline-flex items-center gap-1.5 rounded-lg bg-white/14 px-3 py-1.5 text-xs font-medium text-white ring-1 ring-white/25 backdrop-blur-sm transition-colors hover:bg-white/22"
            >
              <Activity className="h-3.5 w-3.5" />
              Results
            </Link>
            <Link
              to="/explorer"
              className="inline-flex items-center gap-1.5 rounded-lg bg-white/14 px-3 py-1.5 text-xs font-medium text-white ring-1 ring-white/25 backdrop-blur-sm transition-colors hover:bg-white/22"
            >
              <GitGraph className="h-3.5 w-3.5" />
              Graph
            </Link>
            <Link
              to="/evidence"
              className="inline-flex items-center gap-1.5 rounded-lg bg-white/14 px-3 py-1.5 text-xs font-medium text-white ring-1 ring-white/25 backdrop-blur-sm transition-colors hover:bg-white/22"
            >
              <FileCode2 className="h-3.5 w-3.5" />
              Evidence
            </Link>
          </div>
        </div>
      </section>

      <AnalysisCoverageBanner coverage={activeResult.analysis_coverage} />

      {/* Prominent unresolved calls alert */}
      {unresolvedCount > 0 && (
        <section
          role="alert"
          className="rounded-2xl border border-amber-300 bg-gradient-to-r from-amber-50 to-orange-50/60 p-4 text-amber-950 shadow-xs"
        >
          <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
            <div className="flex items-start gap-2.5">
              <span className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-amber-100 text-amber-700">
                <AlertTriangle className="h-4 w-4" />
              </span>
              <div className="space-y-1 text-xs leading-relaxed">
                <p className="font-semibold">
                  {unresolvedCount.toLocaleString()} unresolved call(s) were not
                  traversed as confirmed dependency edges
                </p>
                <p className="text-amber-900">
                  {zeroResolvedImpacts ? (
                    <>
                      <strong>
                        Zero resolved impacts does NOT prove no code is
                        affected.
                      </strong>{" "}
                      Even when risk is{" "}
                      <strong>
                        {risk_assessment.risk_category ?? risk_assessment.level}
                      </strong>
                      , unresolved calls represent blind spots that conservative
                      static analysis refused to guess.
                    </>
                  ) : (
                    <>
                      Unresolved calls remain outside BFS traversal. Additional
                      manual review is recommended where resolution is low.
                    </>
                  )}
                </p>
              </div>
            </div>
            <Link
              to="/explorer"
              className="shrink-0 rounded-lg border border-amber-300 bg-white px-3.5 py-1.5 text-xs font-semibold text-amber-900 shadow-xs transition-colors hover:bg-amber-100"
            >
              Inspect in Explorer
            </Link>
          </div>
        </section>
      )}

      {/* Criticality Guardrail Escalation Notice (when averaging would hide severe blast radius) */}
      {risk_assessment.guardrail_applied && (
        <section
          role="alert"
          className="rounded-2xl border border-orange-300 bg-gradient-to-r from-orange-50 to-amber-50/70 p-4 text-xs text-orange-950 shadow-xs"
        >
          <div className="flex items-start gap-2.5">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-orange-600" />
            <div className="space-y-0.5">
              <div className="font-semibold">
                Criticality Guardrail Applied
              </div>
              <p className="leading-relaxed text-orange-900/90">
                {risk_assessment.guardrail_applied}
              </p>
            </div>
          </div>
        </section>
      )}

      {/* A. Animated Radial Gauge + B. Separate Analysis Confidence Card */}
      <div className="grid gap-5 lg:grid-cols-12">
        <div className="cl-stagger-1 lg:col-span-4">
          <RiskGauge
            score={displayScore}
            level={risk_assessment.level}
            category={risk_assessment.risk_category}
            disclaimer={risk_assessment.disclaimer}
          />
        </div>

        <div className="cl-stagger-2 lg:col-span-8">
          {conf ? (
            <div className="surface-card flex h-full flex-col justify-between gap-5 rounded-2xl border-teal-200/80 bg-gradient-to-br from-white via-white to-teal-50/55 p-6">
              <div className="space-y-4">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div>
                    <div className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-teal-700">
                      <ShieldCheck className="h-3.5 w-3.5" />
                      Analysis Confidence (Separate from Risk)
                    </div>
                    <p className="mt-1 text-xs text-ink-muted">
                      Measures how complete and reliable the static evidence is
                      — not how likely a bug is.
                    </p>
                  </div>
                  <div className="flex items-center gap-2.5">
                    <AnimatedNumber
                      value={conf.score_pct}
                      suffix="%"
                      className="font-mono text-3xl font-bold tracking-tight text-ink"
                    />
                    <span
                      className={cn(
                        "rounded-md border px-2.5 py-0.5 text-xs font-bold",
                        confidenceBandTone(conf.band),
                      )}
                    >
                      {conf.band}
                    </span>
                  </div>
                </div>

                {/* Animated horizontal confidence bars */}
                <div className="grid gap-3 sm:grid-cols-2">
                  {[
                    ["Language Coverage", conf.language_coverage_pct, "emerald" as const, 0],
                    ["Factor Availability", conf.factor_availability_pct, "indigo" as const, 80],
                    ["Resolution Ratio", conf.resolution_ratio_pct, "teal" as const, 160],
                    ["Match Completeness", conf.match_completeness_pct, "indigo" as const, 240],
                  ].map(([label, val, tone, delay]) => (
                    <div
                      key={label as string}
                      className="space-y-1.5 rounded-xl border border-teal-100/90 bg-white/85 p-3"
                    >
                      <div className="flex items-center justify-between text-xs">
                        <span className="font-medium text-ink-secondary">
                          {label as string}
                        </span>
                        <span className="font-mono font-bold text-ink">
                          {val === null ? "N/A" : `${val}%`}
                        </span>
                      </div>
                      <AnimatedBar
                        value={(val as number | null) ?? 0}
                        tone={val === null ? "slate" : (tone as "emerald" | "indigo" | "teal")}
                        height="sm"
                        delayMs={delay as number}
                        label={label as string}
                      />
                    </div>
                  ))}
                </div>

                {conf.reasons.length > 0 && (
                  <ul className="space-y-1 text-xs text-ink-secondary">
                    {conf.reasons.map((r) => (
                      <li key={r} className="flex items-start gap-2">
                        <span className="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-teal-500" />
                        <span>{r}</span>
                      </li>
                    ))}
                  </ul>
                )}
              </div>

              <div className="flex items-start gap-2 rounded-xl border border-cyan-200 bg-cyan-50/75 px-3.5 py-2.5 text-[11px] text-cyan-950">
                <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 text-cyan-700" />
                <span>{conf.disclaimer}</span>
              </div>
            </div>
          ) : (
            <CompletenessBar
              dataCompletenessPct={risk_assessment.data_completeness_pct}
              factors={risk_assessment.factors}
            />
          )}
        </div>
      </div>

      {/* C. Four Risk Dimensions with Animated Progress Bars */}
      {dimensions.length > 0 && (
        <section className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="text-sm font-bold tracking-tight text-ink">
              Risk Intelligence Dimensions (4)
            </h3>
            <span className="rounded-full border border-indigo-100 bg-indigo-50 px-3 py-0.5 text-[11px] font-medium text-indigo-800">
              Weights: Impact 35 · Complexity 20 · Tests 20 · Resolution 25
            </span>
          </div>
          <div className="grid gap-4 md:grid-cols-2">
            {dimensions.map((d, idx) => {
              const meta = DIMENSION_META[d.kind] ?? {
                label: d.kind,
                icon: Layers,
                iconBg: "bg-indigo-100 text-indigo-700",
                barTone: "indigo" as const,
              };
              const Icon = meta.icon;
              return (
                <div
                  key={d.kind}
                  className={cn(
                    "surface-card card-interactive space-y-3.5 rounded-2xl p-5",
                    `cl-stagger-${(idx % 4) + 1}`,
                  )}
                >
                  <div className="flex items-center justify-between gap-3">
                    <div className="flex items-center gap-2.5">
                      <span
                        className={cn(
                          "flex h-9 w-9 items-center justify-center rounded-xl",
                          meta.iconBg,
                        )}
                      >
                        <Icon className="h-4 w-4" />
                      </span>
                      <div>
                        <h4 className="text-sm font-semibold text-ink">
                          {meta.label}
                        </h4>
                        <span className="text-[11px] text-ink-subtle">
                          Weight: {d.base_weight} / 100
                        </span>
                      </div>
                    </div>
                    <div className="text-right">
                      <div className="font-mono text-lg font-bold text-ink">
                        {d.normalized_score === null
                          ? "N/A"
                          : `${d.normalized_score}/100`}
                      </div>
                      <div className="font-mono text-[10.5px] font-medium text-ink-muted">
                        {d.weighted_contribution === null
                          ? "Excluded"
                          : `+${d.weighted_contribution} pts`}
                      </div>
                    </div>
                  </div>

                  <AnimatedBar
                    value={d.normalized_score ?? 0}
                    tone={scoreToTone(d.normalized_score)}
                    delayMs={idx * 90}
                    label={`${meta.label} score`}
                  />

                  <p className="text-xs leading-relaxed text-ink-muted">
                    {d.explanation}
                  </p>
                </div>
              );
            })}
          </div>
        </section>
      )}

      {/* D. Synthesized Risk Explanation & Directional Drivers */}
      {(risk_assessment.summary_explanation || drivers.length > 0) && (
        <section className="surface-card space-y-4 rounded-2xl border-indigo-100 p-6">
          {risk_assessment.summary_explanation && (
            <div className="rounded-xl border border-indigo-100 bg-gradient-to-r from-indigo-50/75 via-violet-50/45 to-cyan-50/40 p-4">
              <h3 className="text-[11px] font-semibold uppercase tracking-wider text-[#3730a3]">
                Why This Change Received This Risk Level
              </h3>
              <p className="mt-1.5 text-sm leading-relaxed text-ink">
                {risk_assessment.summary_explanation}
              </p>
            </div>
          )}

          {drivers.length > 0 && (
            <div className="grid gap-3 sm:grid-cols-2">
              {drivers.map((dr) => {
                const DirIcon =
                  dr.direction === "INCREASES"
                    ? ArrowUpRight
                    : dr.direction === "DECREASES"
                      ? ArrowDownRight
                      : HelpCircle;
                const borderTint =
                  dr.direction === "INCREASES"
                    ? "border-l-orange-500 bg-orange-50/35"
                    : dr.direction === "DECREASES"
                      ? "border-l-emerald-500 bg-emerald-50/35"
                      : "border-l-amber-500 bg-amber-50/35";
                const meta = DIMENSION_META[dr.dimension];
                return (
                  <div
                    key={dr.dimension}
                    className={cn(
                      "flex items-start gap-3 rounded-xl border border-border-subtle border-l-4 p-3.5",
                      borderTint,
                    )}
                  >
                    <span
                      className={cn(
                        "inline-flex shrink-0 items-center gap-1 rounded-md border px-2 py-0.5 text-[10px] font-bold",
                        driverDirectionTone(dr.direction),
                      )}
                    >
                      <DirIcon className="h-3 w-3" />
                      {dr.direction}
                    </span>
                    <div className="min-w-0 space-y-0.5 text-xs">
                      <div className="font-semibold text-ink">
                        {meta?.label ?? dr.dimension}
                        {dr.contribution_pts !== null && (
                          <span className="ml-2 font-mono text-[11px] font-medium text-ink-muted">
                            +{dr.contribution_pts} pts
                          </span>
                        )}
                      </div>
                      <p className="text-ink-muted">{dr.explanation}</p>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>
      )}

      {/* Summary Facts & Stacked Resolution Breakdown Bar */}
      <section className="surface-card space-y-4 rounded-2xl p-5">
        <h3 className="text-[11px] font-semibold uppercase tracking-wider text-ink-subtle">
          Summary Facts &amp; Dependency Resolution Breakdown
        </h3>
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
          {[
            ["Matched Fn", sf.matched_changed_function_count, "text-[#7c3aed]"],
            ["Changed Files", sf.changed_file_count, "text-ink"],
            ["Unique Impacted", sf.unique_impacted_function_count, "text-cyan-700"],
            ["Max Depth", sf.max_impact_depth, "text-[#3730a3]"],
            ["Unresolved Calls", sf.unresolved_call_count, "text-amber-700"],
            ["Skipped Changes", sf.skipped_change_count, "text-slate-700"],
          ].map(([label, value, tone]) => (
            <div
              key={label as string}
              className="rounded-xl border border-border-subtle bg-[#f9f8fd] p-3"
            >
              <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-subtle">
                {label}
              </div>
              <div className={cn("mt-1 font-mono text-xl font-bold", tone)}>
                {(value as number).toLocaleString()}
              </div>
            </div>
          ))}
        </div>

        {rm && rm.total_call_sites > 0 && (
          <div className="space-y-2 border-t border-border-subtle pt-3">
            <div className="flex h-3 w-full overflow-hidden rounded-full bg-slate-100">
              <div
                style={{
                  width: `${(rm.resolved_call_sites / rm.total_call_sites) * 100}%`,
                }}
                className="bg-teal-500 transition-all duration-700"
                title={`Resolved: ${rm.resolved_call_sites}`}
              />
              <div
                style={{
                  width: `${(rm.ambiguous_call_sites / rm.total_call_sites) * 100}%`,
                }}
                className="bg-orange-400 transition-all duration-700"
                title={`Ambiguous: ${rm.ambiguous_call_sites}`}
              />
              <div
                style={{
                  width: `${(rm.unsupported_call_sites / rm.total_call_sites) * 100}%`,
                }}
                className="bg-slate-400 transition-all duration-700"
                title={`Unsupported: ${rm.unsupported_call_sites}`}
              />
              <div
                style={{
                  width: `${(rm.unresolved_call_sites / rm.total_call_sites) * 100}%`,
                }}
                className="bg-amber-400 transition-all duration-700"
                title={`Unresolved: ${rm.unresolved_call_sites}`}
              />
            </div>
            <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs font-mono text-ink-secondary">
              <span>Total: {rm.total_call_sites.toLocaleString()}</span>
              <span className="text-teal-700">
                ● Resolved: {rm.resolved_call_sites.toLocaleString()}
              </span>
              <span className="text-amber-700">
                ● Unresolved: {rm.unresolved_call_sites.toLocaleString()}
              </span>
              <span className="text-orange-700">
                ● Ambiguous: {rm.ambiguous_call_sites.toLocaleString()}
              </span>
              <span className="text-slate-600">
                ● Unsupported: {rm.unsupported_call_sites.toLocaleString()}
              </span>
              {typeof rm.external_call_sites === "number" &&
                rm.external_call_sites > 0 && (
                  <span className="text-indigo-700">
                    ● External (not penalized):{" "}
                    {rm.external_call_sites.toLocaleString()}
                  </span>
                )}
              {typeof rm.internal_unresolved_call_sites === "number" &&
                rm.external_call_sites !== undefined &&
                rm.external_call_sites > 0 && (
                  <span className="text-amber-800">
                    ● Internal unresolved:{" "}
                    {rm.internal_unresolved_call_sites.toLocaleString()}
                  </span>
                )}
            </div>
          </div>
        )}
      </section>

      {/* Detailed v1 evidence factors */}
      <section className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-bold tracking-tight text-ink">
            Detailed Evidence Factors (4)
          </h3>
          <span className="text-xs text-ink-subtle">
            Only <code className="font-mono text-emerald-700">Available</code>{" "}
            factors contribute to the score; remaining weights re-normalize to
            100.
          </span>
        </div>

        {conf && (
          <CompletenessBar
            dataCompletenessPct={risk_assessment.data_completeness_pct}
            factors={risk_assessment.factors}
          />
        )}

        <div className="grid gap-4 lg:grid-cols-2">
          {risk_assessment.factors.map((factor) => (
            <FactorCard key={factor.kind} factor={factor} />
          ))}
        </div>
      </section>

      {hv && (
        <section className="surface-card flex items-start gap-3 rounded-2xl border-slate-200 bg-slate-50/70 p-4">
          <History className="mt-0.5 h-4 w-4 shrink-0 text-slate-600" />
          <div className="space-y-0.5 text-xs">
            <div className="font-semibold text-ink">
              Historical Validation Feasibility (Excluded from Risk Score)
            </div>
            <p className="leading-relaxed text-ink-muted">{hv.summary}</p>
          </div>
        </section>
      )}

      {caveats.length > 0 && (
        <section className="surface-card rounded-2xl p-5">
          <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-ink">
            <AlertCircle className="h-4 w-4 text-amber-600" />
            Caveats &amp; Limitations
          </div>
          <ul className="space-y-1.5 text-xs leading-relaxed text-ink-muted">
            {caveats.map((c) => (
              <li key={c} className="flex items-start gap-2">
                <span className="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-amber-500" />
                <span>{c}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
