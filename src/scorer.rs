/// scorer.rs — Pure, deterministic risk scoring engine (Phase 3, Step 3b)
///
/// Computes an explainable `0..=100` heuristic **review-priority** score from
/// pre-collected evidence signals using exact integer arithmetic.
///
/// # Important semantics
/// - The score is a **heuristic review-priority indicator**, NOT a probability
///   of a runtime bug.
/// - Only `EvidenceStatus::Available` factors contribute to `score` and
///   `data_completeness_pct`. Both `Partial` and `Unavailable` factors are
///   excluded from the score denominator, and remaining available weights are
///   re-normalized to 100.
/// - `TestProtection` reflects **static test presence only** — never runtime
///   execution, pass/fail status, or code coverage.
/// - `unresolved_call_count` and `skipped_change_count` are surfaced as
///   completeness caveats and never converted into fabricated risk points.
/// - Rounding: deterministic half-up integer division `(num + den / 2) / den`
///   for normalization, per-factor `weighted_contribution`, and overall score.
/// - Pure and I/O-free: performs no Git, filesystem, parser, or BFS work.
use crate::git::ChurnStatus;
use crate::impact::CallStep;
use crate::parser::SymbolId;
use std::collections::BTreeSet;

// ---------------------------------------------------------------------------
// Fixed base weights and caps (sum of weights == 100)
// ---------------------------------------------------------------------------

pub const FAN_OUT_WEIGHT: u8 = 35;
pub const DEPTH_WEIGHT: u8 = 25;
pub const CHURN_WEIGHT: u8 = 25;
pub const TEST_PROTECTION_WEIGHT: u8 = 15;

pub const FAN_OUT_CAP: usize = 10;
pub const DEPTH_CAP: usize = 5;
pub const CHURN_CAP_COMMITS: usize = 20;
pub const CHURN_WINDOW_DAYS: u32 = 90;

// ---------------------------------------------------------------------------
// Public data structures
// ---------------------------------------------------------------------------

/// Overall change-level risk assessment (heuristic review priority).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskAssessment {
    /// Heuristic score in `0..=100`, or `None` when no factors are `Available`.
    pub score: Option<u8>,
    /// Classified review-priority band (`Unknown` when `score` is `None`).
    pub level: RiskLevel,
    /// Sum of base weights of `Available` factors (`0..=100`).
    /// `Partial` and `Unavailable` factors are excluded.
    pub data_completeness_pct: u8,
    /// Always in canonical order: FanOut, ImpactDepth, CodeChurn, TestProtection.
    pub factors: Vec<RiskFactor>,
    /// Deterministic caveats covering excluded factors, unresolved calls,
    /// skipped changes, and interpretation disclaimers.
    pub caveats: Vec<String>,
    /// Deduplicated supporting summary facts.
    pub summary_facts: RiskSummaryFacts,
}

/// Heuristic review-priority band (NOT a bug probability).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskLevel {
    Unknown,
    Low,
    Moderate,
    High,
    Critical,
}

impl RiskLevel {
    /// Map an optional `0..=100` score to its review-priority band.
    /// `None` is always `Unknown`, never `Low`.
    pub fn from_score(score: Option<u8>) -> Self {
        match score {
            None => RiskLevel::Unknown,
            Some(0..=24) => RiskLevel::Low,
            Some(25..=49) => RiskLevel::Moderate,
            Some(50..=74) => RiskLevel::High,
            Some(_) => RiskLevel::Critical,
        }
    }
}

/// Canonical identifier for each risk factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskFactorKind {
    DependencyFanOut,
    ImpactDepth,
    CodeChurn,
    TestProtection,
}

/// Completeness status of the evidence backing a risk factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceStatus {
    /// Complete snapshot evidence — contributes to score and completeness.
    Available,
    /// Truncated/incomplete evidence — excluded from score and completeness.
    Partial,
    /// Missing/failed evidence — excluded from score and completeness.
    Unavailable,
}

/// Distinguishes direct measurements from heuristic proxy mappings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalNature {
    MeasuredFact,
    Heuristic,
}

/// One explainable factor contributing to `RiskAssessment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskFactor {
    pub kind: RiskFactorKind,
    pub nature: SignalNature,
    pub status: EvidenceStatus,
    /// Fixed configured base weight (35, 25, 25, or 15).
    pub base_weight: u8,
    /// Normalized factor score in `0..=100` (`None` when `Unavailable`).
    pub normalized_score: Option<u8>,
    /// Contribution after available-weight renormalization:
    /// `round_div(normalized_score * base_weight, available_weight_sum)`.
    /// `Some` only when `status == EvidenceStatus::Available`.
    pub weighted_contribution: Option<u8>,
    pub explanation: String,
    pub evidence: Vec<RiskEvidence>,
}

/// Typed, structured evidence backing a `RiskFactor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RiskEvidence {
    FanOut {
        unique_impacted_count: usize,
        direct_impacted_count: usize,
        indirect_impacted_count: usize,
    },
    Depth {
        max_impact_depth: usize,
        witness_caller: Option<SymbolId>,
        witness_path: Vec<CallStep>,
    },
    FileChurn {
        file: String,
        distinct_commit_count: usize,
        window_days: u32,
        commits_inspected: usize,
        truncated: bool,
        churn_status: ChurnStatus,
    },
    TestProtection {
        has_inline_tests: bool,
        associated_integration_test_files: Vec<String>,
        repo_has_tests: bool,
    },
    Unavailable {
        reason: String,
    },
}

/// Deduplicated supporting summary facts for a change set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiskSummaryFacts {
    pub matched_changed_function_count: usize,
    pub changed_file_count: usize,
    pub unique_impacted_function_count: usize,
    pub max_impact_depth: usize,
    pub unresolved_call_count: usize,
    pub skipped_change_count: usize,
}

/// Typed fan-out signal derived from resolved dependency edges only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanOutSignal {
    pub unique_impacted_count: usize,
    pub direct_impacted_count: usize,
    pub indirect_impacted_count: usize,
}

/// Typed impact-depth signal derived from shortest BFS paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepthSignal {
    pub max_impact_depth: usize,
    pub witness_caller: Option<SymbolId>,
    pub witness_path: Vec<CallStep>,
}

/// Typed file-level churn signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChurnEntry {
    pub file: String,
    pub distinct_commit_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChurnSignal {
    pub files: Vec<FileChurnEntry>,
    pub window_days: u32,
    pub commits_inspected: usize,
    pub truncated: bool,
    pub status: ChurnStatus,
}

/// Typed static test-presence signal (heuristic only, NOT code coverage).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestProtectionSignal {
    pub has_inline_tests: bool,
    pub associated_integration_test_files: Vec<String>,
    pub repo_has_tests: bool,
}

/// Complete typed signal bundle passed to `score_from_signals`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoringSignals {
    pub fan_out: Option<FanOutSignal>,
    pub depth: Option<DepthSignal>,
    pub churn: Option<ChurnSignal>,
    pub test_protection: Option<TestProtectionSignal>,
    pub summary_facts: RiskSummaryFacts,
}

// ---------------------------------------------------------------------------
// Pure deterministic scoring API
// ---------------------------------------------------------------------------

/// Compute a deterministic `RiskAssessment` from typed pre-collected signals.
///
/// Only `EvidenceStatus::Available` factors contribute to `score` and
/// `data_completeness_pct`. Both `Partial` and `Unavailable` factors are
/// excluded from the denominator, and the remaining available weights are
/// re-normalized to 100.
///
/// # Rounding
/// All divisions use deterministic half-up integer rounding:
/// `round_div(num, den) = (num + den / 2) / den`.
pub fn score_from_signals(signals: &ScoringSignals) -> RiskAssessment {
    let fan_out_factor = build_fan_out_factor(signals.fan_out.as_ref());
    let depth_factor = build_depth_factor(signals.depth.as_ref());
    let churn_factor = build_churn_factor(signals.churn.as_ref());
    let test_factor = build_test_protection_factor(signals.test_protection.as_ref());

    // Canonical factor order: Fan-out, Depth, Churn, Test Protection.
    let mut factors = vec![fan_out_factor, depth_factor, churn_factor, test_factor];

    let available_weight_sum: u64 = factors
        .iter()
        .filter(|f| f.status == EvidenceStatus::Available)
        .map(|f| u64::from(f.base_weight))
        .sum();

    let data_completeness_pct = available_weight_sum.min(100) as u8;

    let score = if available_weight_sum == 0 {
        None
    } else {
        let mut weighted_numerator: u64 = 0;
        for f in &mut factors {
            if f.status == EvidenceStatus::Available
                && let Some(norm) = f.normalized_score
            {
                let term = u64::from(norm) * u64::from(f.base_weight);
                weighted_numerator += term;
                // Factor contribution after available-weight renormalization:
                // round_div(normalized_score * base_weight, available_weight_sum).
                f.weighted_contribution =
                    Some(round_div(term, available_weight_sum).min(100) as u8);
            }
        }
        Some(round_div(weighted_numerator, available_weight_sum).min(100) as u8)
    };

    let caveats = build_caveats(&factors, signals);

    RiskAssessment {
        score,
        level: RiskLevel::from_score(score),
        data_completeness_pct,
        factors,
        caveats,
        summary_facts: signals.summary_facts,
    }
}

// ---------------------------------------------------------------------------
// Private factor builders and deterministic helpers
// ---------------------------------------------------------------------------

fn build_fan_out_factor(signal: Option<&FanOutSignal>) -> RiskFactor {
    match signal {
        None => RiskFactor {
            kind: RiskFactorKind::DependencyFanOut,
            nature: SignalNature::MeasuredFact,
            status: EvidenceStatus::Unavailable,
            base_weight: FAN_OUT_WEIGHT,
            normalized_score: None,
            weighted_contribution: None,
            explanation: "Dependency fan-out evidence is unavailable.".to_string(),
            evidence: vec![RiskEvidence::Unavailable {
                reason: "No resolved fan-out signal supplied.".to_string(),
            }],
        },
        Some(s) => {
            let norm = linear_cap_score(s.unique_impacted_count, FAN_OUT_CAP);
            RiskFactor {
                kind: RiskFactorKind::DependencyFanOut,
                nature: SignalNature::MeasuredFact,
                status: EvidenceStatus::Available,
                base_weight: FAN_OUT_WEIGHT,
                normalized_score: Some(norm),
                weighted_contribution: None,
                explanation: format!(
                    "{} unique impacted function(s) ({} direct, {} indirect); cap at {}.",
                    s.unique_impacted_count,
                    s.direct_impacted_count,
                    s.indirect_impacted_count,
                    FAN_OUT_CAP
                ),
                evidence: vec![RiskEvidence::FanOut {
                    unique_impacted_count: s.unique_impacted_count,
                    direct_impacted_count: s.direct_impacted_count,
                    indirect_impacted_count: s.indirect_impacted_count,
                }],
            }
        }
    }
}

fn build_depth_factor(signal: Option<&DepthSignal>) -> RiskFactor {
    match signal {
        None => RiskFactor {
            kind: RiskFactorKind::ImpactDepth,
            nature: SignalNature::MeasuredFact,
            status: EvidenceStatus::Unavailable,
            base_weight: DEPTH_WEIGHT,
            normalized_score: None,
            weighted_contribution: None,
            explanation: "Impact depth evidence is unavailable.".to_string(),
            evidence: vec![RiskEvidence::Unavailable {
                reason: "No BFS impact-depth signal supplied.".to_string(),
            }],
        },
        Some(s) => {
            let norm = linear_cap_score(s.max_impact_depth, DEPTH_CAP);
            RiskFactor {
                kind: RiskFactorKind::ImpactDepth,
                nature: SignalNature::MeasuredFact,
                status: EvidenceStatus::Available,
                base_weight: DEPTH_WEIGHT,
                normalized_score: Some(norm),
                weighted_contribution: None,
                explanation: format!(
                    "Maximum shortest-path impact depth is {} hop(s); cap at {}.",
                    s.max_impact_depth, DEPTH_CAP
                ),
                evidence: vec![RiskEvidence::Depth {
                    max_impact_depth: s.max_impact_depth,
                    witness_caller: s.witness_caller.clone(),
                    witness_path: s.witness_path.clone(),
                }],
            }
        }
    }
}

fn build_churn_factor(signal: Option<&ChurnSignal>) -> RiskFactor {
    let Some(s) = signal else {
        return RiskFactor {
            kind: RiskFactorKind::CodeChurn,
            nature: SignalNature::MeasuredFact,
            status: EvidenceStatus::Unavailable,
            base_weight: CHURN_WEIGHT,
            normalized_score: None,
            weighted_contribution: None,
            explanation: "Code churn evidence is unavailable.".to_string(),
            evidence: vec![RiskEvidence::Unavailable {
                reason: "No file-level churn report supplied.".to_string(),
            }],
        };
    };

    // Deduplicate file entries deterministically by path, keeping max count.
    let mut sorted: Vec<&FileChurnEntry> = s.files.iter().collect();
    sorted.sort_by(|a, b| {
        (&a.file, std::cmp::Reverse(a.distinct_commit_count))
            .cmp(&(&b.file, std::cmp::Reverse(b.distinct_commit_count)))
    });
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let unique: Vec<&FileChurnEntry> = sorted
        .into_iter()
        .filter(|e| seen.insert(e.file.as_str()))
        .collect();

    if unique.is_empty() {
        return RiskFactor {
            kind: RiskFactorKind::CodeChurn,
            nature: SignalNature::MeasuredFact,
            status: EvidenceStatus::Unavailable,
            base_weight: CHURN_WEIGHT,
            normalized_score: None,
            weighted_contribution: None,
            explanation: "No changed files available for code churn scoring.".to_string(),
            evidence: vec![RiskEvidence::Unavailable {
                reason: "Churn report contained no per-file entries.".to_string(),
            }],
        };
    }

    let evidence: Vec<RiskEvidence> = unique
        .iter()
        .map(|e| RiskEvidence::FileChurn {
            file: e.file.clone(),
            distinct_commit_count: e.distinct_commit_count,
            window_days: s.window_days,
            commits_inspected: s.commits_inspected,
            truncated: s.truncated,
            churn_status: s.status,
        })
        .collect();

    let max_count = unique
        .iter()
        .map(|e| e.distinct_commit_count)
        .max()
        .unwrap_or(0);

    match s.status {
        ChurnStatus::Complete if !s.truncated => {
            let norm = linear_cap_score(max_count, CHURN_CAP_COMMITS);
            RiskFactor {
                kind: RiskFactorKind::CodeChurn,
                nature: SignalNature::MeasuredFact,
                status: EvidenceStatus::Available,
                base_weight: CHURN_WEIGHT,
                normalized_score: Some(norm),
                weighted_contribution: None,
                explanation: format!(
                    "Max {} distinct commit(s) across {} file(s) in {}-day window (cap {}); file-level only.",
                    max_count,
                    unique.len(),
                    s.window_days,
                    CHURN_CAP_COMMITS
                ),
                evidence,
            }
        }
        ChurnStatus::Partial | ChurnStatus::Complete => {
            // Partial (or truncated) churn MUST NOT contribute to score or completeness.
            RiskFactor {
                kind: RiskFactorKind::CodeChurn,
                nature: SignalNature::MeasuredFact,
                status: EvidenceStatus::Partial,
                base_weight: CHURN_WEIGHT,
                normalized_score: None,
                weighted_contribution: None,
                explanation: format!(
                    "Churn scan is partial ({} commit(s) inspected, truncated={}); excluded from score and completeness.",
                    s.commits_inspected, s.truncated
                ),
                evidence,
            }
        }
        ChurnStatus::InsufficientHistory => RiskFactor {
            kind: RiskFactorKind::CodeChurn,
            nature: SignalNature::MeasuredFact,
            status: EvidenceStatus::Unavailable,
            base_weight: CHURN_WEIGHT,
            normalized_score: None,
            weighted_contribution: None,
            explanation: "Churn history is insufficient; excluded from score and completeness."
                .to_string(),
            evidence,
        },
    }
}

fn build_test_protection_factor(signal: Option<&TestProtectionSignal>) -> RiskFactor {
    let Some(s) = signal else {
        return RiskFactor {
            kind: RiskFactorKind::TestProtection,
            nature: SignalNature::Heuristic,
            status: EvidenceStatus::Unavailable,
            base_weight: TEST_PROTECTION_WEIGHT,
            normalized_score: None,
            weighted_contribution: None,
            explanation: "Test discovery failed or is unavailable; excluded from score."
                .to_string(),
            evidence: vec![RiskEvidence::Unavailable {
                reason: "Test discovery signal unavailable.".to_string(),
            }],
        };
    };

    let mut assoc = s.associated_integration_test_files.clone();
    assoc.sort();
    assoc.dedup();
    let has_integration = !assoc.is_empty();

    let (norm, desc) = if !s.repo_has_tests {
        (
            100u8,
            "No detectable automated tests found in repository (heuristic score 100; not proof of zero external testing).",
        )
    } else {
        match (s.has_inline_tests, has_integration) {
            (true, true) => (
                0u8,
                "Inline tests and associated integration tests detected (static presence only, not coverage).",
            ),
            (true, false) => (
                30u8,
                "Inline tests detected only (static presence only, not coverage).",
            ),
            (false, true) => (
                40u8,
                "Associated integration tests detected only (static presence only, not coverage).",
            ),
            (false, false) => (
                75u8,
                "Repository has tests, but no association detected for the changed code (static presence only, not coverage).",
            ),
        }
    };

    RiskFactor {
        kind: RiskFactorKind::TestProtection,
        nature: SignalNature::Heuristic,
        status: EvidenceStatus::Available,
        base_weight: TEST_PROTECTION_WEIGHT,
        normalized_score: Some(norm),
        weighted_contribution: None,
        explanation: desc.to_string(),
        evidence: vec![RiskEvidence::TestProtection {
            has_inline_tests: s.has_inline_tests,
            associated_integration_test_files: assoc,
            repo_has_tests: s.repo_has_tests,
        }],
    }
}

fn build_caveats(factors: &[RiskFactor], signals: &ScoringSignals) -> Vec<String> {
    let mut caveats: Vec<String> = Vec::new();

    // Canonical factor order guarantees deterministic caveat ordering.
    for f in factors {
        match f.status {
            EvidenceStatus::Partial => caveats.push(format!(
                "{:?} evidence is partial and excluded from both score and completeness.",
                f.kind
            )),
            EvidenceStatus::Unavailable => caveats.push(format!(
                "{:?} evidence is unavailable and excluded from both score and completeness.",
                f.kind
            )),
            EvidenceStatus::Available => {}
        }
    }

    if signals.summary_facts.unresolved_call_count > 0 {
        caveats.push(format!(
            "{} unresolved call(s) were excluded from dependency fan-out and the numeric score.",
            signals.summary_facts.unresolved_call_count
        ));
    }
    if signals.summary_facts.skipped_change_count > 0 {
        caveats.push(format!(
            "{} skipped change(s) have no target-graph match and were excluded from fan-out and depth.",
            signals.summary_facts.skipped_change_count
        ));
    }

    caveats.push(
        "Test protection is a static presence heuristic only and does not claim test execution, pass status, or code coverage.".to_string(),
    );
    caveats.push(
        "Overall score is a heuristic review-priority indicator, not a probability of a bug."
            .to_string(),
    );

    caveats
}

/// Deterministic half-up integer rounding: `(num + den / 2) / den`.
fn round_div(num: u64, den: u64) -> u64 {
    if den == 0 {
        return 0;
    }
    (num + den / 2) / den
}

fn linear_cap_score(value: usize, cap: usize) -> u8 {
    if cap == 0 {
        return 0;
    }
    let clamped = value.min(cap) as u64;
    round_div(clamped * 100, cap as u64).min(100) as u8
}

// ===========================================================================
// Advanced Risk Intelligence Engine (deterministic, configurable, v2)
// ===========================================================================
//
// Improves on the original 4-factor heuristic (`score_from_signals`) by:
// 1. Separating **Risk** from **Analysis Confidence** (never presenting a
//    poorly-resolved repo as 100% complete / reassuringly Low risk).
// 2. Combining fan-out, depth, and dependency-path breadth inside ONE unified
//    `DependencyImpact` dimension to eliminate fan-out/depth double-counting.
// 3. Adding **Change Complexity** (added/modified/deleted functions + churn).
// 4. Adding **Dependency Resolution Quality** (resolved vs unresolved calls,
//    unsupported source files, and skipped changes).
// 5. Distinguishing changed associated test files from static presence alone
//    (never claiming runtime coverage).
// 6. Producing evidence-backed explanations, directional risk drivers, and a
//    strictly separate historical-validation feasibility report.

/// Configurable integer weights for the 4 non-overlapping risk dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiskWeights {
    pub dependency_impact: u8,
    pub change_complexity: u8,
    pub test_protection: u8,
    pub resolution_quality: u8,
}

impl Default for RiskWeights {
    fn default() -> Self {
        RiskWeights {
            dependency_impact: 35,
            change_complexity: 20,
            test_protection: 20,
            resolution_quality: 25,
        }
    }
}

/// Risk category aligned with the Phase 1 specification (`UNKNOWN` when evidence is insufficient).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskCategory {
    Unknown,
    Low,
    Medium,
    High,
    Critical,
}

impl RiskCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            RiskCategory::Unknown => "UNKNOWN",
            RiskCategory::Low => "LOW",
            RiskCategory::Medium => "MEDIUM",
            RiskCategory::High => "HIGH",
            RiskCategory::Critical => "CRITICAL",
        }
    }

    pub fn from_score(score: Option<u8>) -> Self {
        match score {
            None => RiskCategory::Unknown,
            Some(0..=24) => RiskCategory::Low,
            Some(25..=49) => RiskCategory::Medium,
            Some(50..=74) => RiskCategory::High,
            Some(_) => RiskCategory::Critical,
        }
    }
}

/// Confidence band reflecting completeness/reliability of static evidence
/// (NOT a statistically calibrated probability).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConfidenceBand {
    None,
    Low,
    Medium,
    High,
}

impl ConfidenceBand {
    pub fn as_str(self) -> &'static str {
        match self {
            ConfidenceBand::None => "NONE",
            ConfidenceBand::Low => "LOW",
            ConfidenceBand::Medium => "MEDIUM",
            ConfidenceBand::High => "HIGH",
        }
    }
}

/// Separate analysis-confidence assessment reported alongside risk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisConfidence {
    pub score_pct: u8,
    pub band: ConfidenceBand,
    pub language_coverage_pct: u8,
    pub factor_availability_pct: u8,
    pub resolution_ratio_pct: Option<u8>,
    pub match_completeness_pct: Option<u8>,
    pub reasons: Vec<String>,
    pub disclaimer: &'static str,
}

/// Canonical dimension identifiers in the v2 risk intelligence model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskDimensionKind {
    DependencyImpact,
    ChangeComplexity,
    TestProtection,
    ResolutionQuality,
}

impl RiskDimensionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RiskDimensionKind::DependencyImpact => "DependencyImpact",
            RiskDimensionKind::ChangeComplexity => "ChangeComplexity",
            RiskDimensionKind::TestProtection => "TestProtection",
            RiskDimensionKind::ResolutionQuality => "ResolutionQuality",
        }
    }
}

/// Individual dimension result inside [`RiskIntelligenceReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskDimensionScore {
    pub kind: RiskDimensionKind,
    pub status: EvidenceStatus,
    pub base_weight: u8,
    pub normalized_score: Option<u8>,
    pub weighted_contribution: Option<u8>,
    pub explanation: String,
}

/// Directional driver explaining what pushed risk up, down, or added uncertainty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskDriver {
    pub dimension: &'static str,
    pub direction: &'static str, // "INCREASES" | "DECREASES" | "UNCERTAIN"
    pub contribution_pts: Option<u8>,
    pub explanation: String,
}

/// Strictly informational feasibility assessment for future historical validation.
/// Never mixed into the primary risk score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalValidationReport {
    pub feasible: bool,
    pub commits_inspected: usize,
    pub fix_keyword_commits: usize,
    pub revert_commits: usize,
    pub truncated: bool,
    pub summary: String,
}

/// Per-file aggregated static test-protection summary for Risk Intelligence v2.
///
/// Aggregating per changed production file prevents one matched test edit from
/// granting maximum protection to an entire multi-file commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerFileTestProtection {
    pub total_production_files: usize,
    pub files_with_assoc_tests_changed: usize,
    pub files_with_static_tests_only: usize,
    pub files_without_detected_tests: usize,
    /// Mean half-up rounded score across all changed production files (`0..=100`).
    pub aggregated_risk_score: u8,
    pub repo_has_tests: bool,
}

/// Typed input bundle for [`assess_risk_intelligence`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskIntelligenceInput {
    pub has_any_changes: bool,
    pub total_changed_files: usize,
    pub analyzed_changed_files: usize,
    pub unsupported_changed_files: usize,
    pub is_partial_coverage: bool,
    pub no_supported_files: bool,

    // Parse / syntax error diagnostics (strictly distinct from warnings & unsupported syntax).
    /// Unique changed analyzed files that emitted `SyntaxError`, `ParseError`, or `UnreadableFile`.
    pub changed_files_with_syntax_errors: usize,
    /// Unique snapshot files (changed or unchanged) that emitted `SyntaxError`, `ParseError`, or `UnreadableFile`.
    pub total_files_with_syntax_errors: usize,

    // Dependency impact (None when graph impact could not be measured).
    pub impact_available: bool,
    pub direct_impacted_count: usize,
    pub indirect_impacted_count: usize,
    pub unique_impacted_count: usize,
    pub max_impact_depth: usize,
    pub important_path_count: usize,

    // Change complexity.
    pub added_function_count: usize,
    pub modified_function_count: usize,
    pub deleted_function_count: usize,
    pub changed_lines_added: usize,
    pub changed_lines_deleted: usize,
    pub matched_changed_function_count: usize,
    pub skipped_change_count: usize,
    pub max_file_churn_90d: Option<usize>,
    pub churn_complete: bool,
    /// Optional AST-verified count of modified public/exported API functions.
    /// `None` when visibility metadata is unavailable for the analyzed language/snapshot.
    pub public_api_change_count: Option<usize>,

    // Test protection (static evidence only — never claims coverage).
    pub test_signal_available: bool,
    pub repo_has_tests: bool,
    pub has_inline_tests: bool,
    pub associated_test_file_count: usize,
    /// Number of changed test files that are **associated** with the changed code.
    pub changed_test_file_count: usize,
    /// Number of changed test files unrelated to the changed code (never reduce risk).
    pub unrelated_changed_test_file_count: usize,
    /// Optional per-file aggregated production test protection (preferred when present).
    pub per_file_test_protection: Option<PerFileTestProtection>,

    // Dependency resolution quality.
    pub resolved_edge_count: usize,
    pub unresolved_call_count: usize,
    pub ambiguous_call_count: usize,
    pub unsupported_call_count: usize,
    pub external_call_count: usize,
    pub internal_unresolved_call_count: usize,

    // Optional read-only historical validation metadata (never scored!).
    pub historical_validation: Option<HistoricalValidationReport>,
}

/// Complete deterministic v2 risk intelligence report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskIntelligenceReport {
    pub score: Option<u8>,
    pub category: RiskCategory,
    /// Non-null when a transparent criticality guardrail escalated `category`
    /// above the raw weighted average so severe blast radius is not hidden.
    pub guardrail_applied: Option<String>,
    pub weights: RiskWeights,
    pub confidence: AnalysisConfidence,
    pub dimensions: Vec<RiskDimensionScore>,
    pub drivers: Vec<RiskDriver>,
    pub summary_explanation: String,
    pub limitations: Vec<String>,
    pub historical_validation: HistoricalValidationReport,
}

const CONFIDENCE_DISCLAIMER: &str = "Analysis confidence reflects the completeness and reliability of available static evidence, not a statistically calibrated probability.";

/// Compute the deterministic, evidence-based v2 risk intelligence report using
/// the provided configurable [`RiskWeights`].
pub fn assess_risk_intelligence(
    input: &RiskIntelligenceInput,
    weights: RiskWeights,
) -> RiskIntelligenceReport {
    let mut limitations: Vec<String> = Vec::new();

    let total_weight = u64::from(weights.dependency_impact)
        + u64::from(weights.change_complexity)
        + u64::from(weights.test_protection)
        + u64::from(weights.resolution_quality);

    // 1. No changes or no supported files -> UNKNOWN risk, NONE confidence.
    if !input.has_any_changes || input.total_changed_files == 0 {
        limitations.push("No changed files exist between the selected refs.".to_string());
        let hv = input.historical_validation.clone().unwrap_or_else(|| {
            default_historical_report("No changes to validate against Git history.")
        });
        return RiskIntelligenceReport {
            score: None,
            category: RiskCategory::Unknown,
            guardrail_applied: None,
            weights,
            confidence: AnalysisConfidence {
                score_pct: 0,
                band: ConfidenceBand::None,
                language_coverage_pct: 0,
                factor_availability_pct: 0,
                resolution_ratio_pct: None,
                match_completeness_pct: None,
                reasons: vec!["No changed files were available to analyze.".to_string()],
                disclaimer: CONFIDENCE_DISCLAIMER,
            },
            dimensions: unavailable_dimensions(weights, "No changed files between refs."),
            drivers: Vec::new(),
            summary_explanation: "UNKNOWN risk: no files changed between the selected commits."
                .to_string(),
            limitations,
            historical_validation: hv,
        };
    }

    if input.no_supported_files || input.analyzed_changed_files == 0 {
        limitations.push(format!(
            "All {} changed file(s) use unsupported languages or file types; static impact, complexity, and test evidence are unavailable.",
            input.unsupported_changed_files.max(input.total_changed_files)
        ));
        let hv = input.historical_validation.clone().unwrap_or_else(|| {
            default_historical_report(
                "Historical validation not performed because no supported files were analyzed.",
            )
        });
        return RiskIntelligenceReport {
            score: None,
            category: RiskCategory::Unknown,
            guardrail_applied: None,
            weights,
            confidence: AnalysisConfidence {
                score_pct: 0,
                band: ConfidenceBand::None,
                language_coverage_pct: 0,
                factor_availability_pct: 0,
                resolution_ratio_pct: None,
                match_completeness_pct: None,
                reasons: vec![
                    "0 of changed files matched a supported static analyzer.".to_string(),
                ],
                disclaimer: CONFIDENCE_DISCLAIMER,
            },
            dimensions: unavailable_dimensions(weights, "No supported source files were analyzed."),
            drivers: vec![RiskDriver {
                dimension: "ResolutionQuality",
                direction: "UNCERTAIN",
                contribution_pts: None,
                explanation: format!(
                    "{} unsupported changed file(s) prevented meaningful risk scoring.",
                    input
                        .unsupported_changed_files
                        .max(input.total_changed_files)
                ),
            }],
            summary_explanation: format!(
                "UNKNOWN Risk: all {} changed file(s) are outside currently supported analyzers, so there is insufficient evidence to compute a reliable risk score. Manual review is required.",
                input
                    .unsupported_changed_files
                    .max(input.total_changed_files)
            ),
            limitations,
            historical_validation: hv,
        };
    }

    // 2. Dimension A — Unified Dependency Impact (no fan-out/path double-counting).
    // Combines caller blast radius (weighted 2× direct + 1× indirect, cap 16) at 65%
    // and shortest-path propagation depth (cap 5) at 35%.
    let dep_dim = if !input.impact_available {
        limitations.push(
            "Dependency impact could not be measured because no changed functions were uniquely matched in the graph."
                .to_string(),
        );
        RiskDimensionScore {
            kind: RiskDimensionKind::DependencyImpact,
            status: EvidenceStatus::Unavailable,
            base_weight: weights.dependency_impact,
            normalized_score: None,
            weighted_contribution: None,
            explanation: "Dependency impact unavailable (no matched graph targets).".to_string(),
        }
    } else {
        let weighted_callers = input
            .direct_impacted_count
            .saturating_mul(2)
            .saturating_add(input.indirect_impacted_count);
        let blast_norm = u64::from(linear_cap_score(weighted_callers, 16));
        let depth_norm = u64::from(linear_cap_score(input.max_impact_depth, DEPTH_CAP));
        let combined = round_div(blast_norm * 65 + depth_norm * 35, 100).min(100) as u8;
        RiskDimensionScore {
            kind: RiskDimensionKind::DependencyImpact,
            status: EvidenceStatus::Available,
            base_weight: weights.dependency_impact,
            normalized_score: Some(combined),
            weighted_contribution: None,
            explanation: format!(
                "{} impacted function(s) ({} direct, {} indirect), max depth {} hop(s) ({} shortest path(s)).",
                input.unique_impacted_count,
                input.direct_impacted_count,
                input.indirect_impacted_count,
                input.max_impact_depth,
                input.important_path_count
            ),
        }
    };

    // 3. Dimension B — Change Complexity (functions + deletions + capped lines + optional churn).
    let fn_weight = input
        .added_function_count
        .saturating_add(input.modified_function_count.saturating_mul(2))
        .saturating_add(input.deleted_function_count.saturating_mul(3));
    let fn_norm = u64::from(linear_cap_score(fn_weight, 20));
    let del_norm = u64::from(linear_cap_score(input.deleted_function_count, 5));
    let total_changed_lines = input
        .changed_lines_added
        .saturating_add(input.changed_lines_deleted);
    // Cap line volume at 200 changed lines so one large generated/refactored diff
    // cannot distort the entire repository risk score.
    let line_norm = u64::from(linear_cap_score(total_changed_lines, 200));
    let (complexity_norm, complexity_status, complexity_note) = match (
        input.max_file_churn_90d,
        input.churn_complete,
    ) {
        (Some(churn), true) => {
            let churn_norm = u64::from(linear_cap_score(churn, CHURN_CAP_COMMITS));
            let score = round_div(
                fn_norm * 35 + del_norm * 25 + line_norm * 20 + churn_norm * 20,
                100,
            )
            .min(100) as u8;
            (
                score,
                EvidenceStatus::Available,
                format!(
                    "{} added, {} modified, {} deleted function(s); {} line(s) changed (+{}/-{}); max 90-day churn {} commit(s).",
                    input.added_function_count,
                    input.modified_function_count,
                    input.deleted_function_count,
                    total_changed_lines,
                    input.changed_lines_added,
                    input.changed_lines_deleted,
                    churn
                ),
            )
        }
        _ => {
            let score =
                round_div(fn_norm * 45 + del_norm * 30 + line_norm * 25, 100).min(100) as u8;
            limitations.push(
                "90-day code churn was partial or unavailable; ChangeComplexity is marked Partial and uses function/line counts only."
                    .to_string(),
            );
            (
                score,
                EvidenceStatus::Partial,
                format!(
                    "{} added, {} modified, {} deleted function(s); {} line(s) changed (+{}/-{}) (churn unavailable/partial).",
                    input.added_function_count,
                    input.modified_function_count,
                    input.deleted_function_count,
                    total_changed_lines,
                    input.changed_lines_added,
                    input.changed_lines_deleted
                ),
            )
        }
    };
    if input.public_api_change_count.is_none() {
        limitations.push(
            "Public/exported API visibility change count is unavailable from current AST metadata and was not guessed."
                .to_string(),
        );
    }
    let complexity_dim = RiskDimensionScore {
        kind: RiskDimensionKind::ChangeComplexity,
        status: complexity_status,
        base_weight: weights.change_complexity,
        normalized_score: Some(complexity_norm),
        weighted_contribution: None,
        explanation: complexity_note,
    };

    // 4. Dimension C — Test Protection (per-file aggregation preferred; conservative non-zero floor).
    let test_dim = if !input.test_signal_available {
        limitations.push(
            "Test discovery was unavailable; test protection excluded from score.".to_string(),
        );
        RiskDimensionScore {
            kind: RiskDimensionKind::TestProtection,
            status: EvidenceStatus::Unavailable,
            base_weight: weights.test_protection,
            normalized_score: None,
            weighted_contribution: None,
            explanation: "Test discovery unavailable (static presence not measured).".to_string(),
        }
    } else if let Some(ref pf) = input.per_file_test_protection {
        if pf.total_production_files == 0 {
            limitations.push(
                "No changed production source files were available for per-file test protection; marked Unavailable."
                    .to_string(),
            );
            RiskDimensionScore {
                kind: RiskDimensionKind::TestProtection,
                status: EvidenceStatus::Unavailable,
                base_weight: weights.test_protection,
                normalized_score: None,
                weighted_contribution: None,
                explanation: "No changed production source files to evaluate (test-only diff or no eligible files)."
                    .to_string(),
            }
        } else {
            let base_desc = if !pf.repo_has_tests {
                format!(
                    "No detectable automated tests in repository across {} production file(s) (not proof of zero testing).",
                    pf.total_production_files
                )
            } else {
                format!(
                    "Per-file aggregation across {} changed production file(s): {} with associated test(s) changed, {} with static tests only, {} without detected tests (static signal only, no runtime coverage; floor 10 per file).",
                    pf.total_production_files,
                    pf.files_with_assoc_tests_changed,
                    pf.files_with_static_tests_only,
                    pf.files_without_detected_tests
                )
            };
            let desc = if input.unrelated_changed_test_file_count > 0 {
                format!(
                    "{base_desc} {} unrelated test file(s) changed and did not reduce risk.",
                    input.unrelated_changed_test_file_count
                )
            } else {
                base_desc
            };
            RiskDimensionScore {
                kind: RiskDimensionKind::TestProtection,
                status: EvidenceStatus::Available,
                base_weight: weights.test_protection,
                normalized_score: Some(pf.aggregated_risk_score.min(100)),
                weighted_contribution: None,
                explanation: desc,
            }
        }
    } else {
        let has_assoc = input.associated_test_file_count > 0;
        let assoc_tests_changed = input.changed_test_file_count > 0;
        let (norm, base_desc) = if !input.repo_has_tests {
            (
                100u8,
                "No detectable automated tests in repository (not proof of zero testing).",
            )
        } else if assoc_tests_changed && has_assoc && input.has_inline_tests {
            (
                10u8,
                "Inline and associated test files detected and associated test files changed (static signal only, no runtime coverage; floor 10).",
            )
        } else if assoc_tests_changed && (has_assoc || input.has_inline_tests) {
            (
                20u8,
                "Associated or inline tests detected and associated test files changed (static signal only, no runtime coverage).",
            )
        } else if input.has_inline_tests && has_assoc {
            (
                40u8,
                "Inline and associated test files exist, but none changed in this diff (static signal only, no runtime coverage).",
            )
        } else if input.has_inline_tests || has_assoc {
            (
                60u8,
                "Some related test files exist, but none changed in this diff (static signal only, no runtime coverage).",
            )
        } else {
            (
                80u8,
                "Repository has tests, but no associated test files were detected for this change (static signal only, no runtime coverage).",
            )
        };
        let desc = if input.unrelated_changed_test_file_count > 0 {
            format!(
                "{base_desc} {} unrelated test file(s) changed and did not reduce risk for this change.",
                input.unrelated_changed_test_file_count
            )
        } else {
            base_desc.to_string()
        };
        RiskDimensionScore {
            kind: RiskDimensionKind::TestProtection,
            status: EvidenceStatus::Available,
            base_weight: weights.test_protection,
            normalized_score: Some(norm),
            weighted_contribution: None,
            explanation: desc,
        }
    };

    // 5. Dimension D — Dependency Resolution & Coverage Quality.
    // Separate external package calls (excluded from internal-resolution penalty),
    // unsupported syntax (lighter uncertainty weight), ambiguous calls, and
    // genuine internal unresolved calls.
    let breakdown_sum = input
        .ambiguous_call_count
        .saturating_add(input.unsupported_call_count)
        .saturating_add(input.external_call_count)
        .saturating_add(input.internal_unresolved_call_count);
    let (ambig_calls, unsup_calls, ext_calls, internal_unres_calls) =
        if breakdown_sum == 0 && input.unresolved_call_count > 0 {
            // Backwards-compatible fallback when a direct caller supplies only unresolved_call_count.
            (0, 0, 0, input.unresolved_call_count)
        } else {
            (
                input.ambiguous_call_count,
                input.unsupported_call_count,
                input.external_call_count,
                input.internal_unresolved_call_count,
            )
        };

    let internal_total_calls = input
        .resolved_edge_count
        .saturating_add(ambig_calls)
        .saturating_add(unsup_calls)
        .saturating_add(internal_unres_calls);
    let resolution_ratio_pct = if internal_total_calls > 0 {
        Some(
            round_div(
                input.resolved_edge_count as u64 * 100,
                internal_total_calls as u64,
            )
            .min(100) as u8,
        )
    } else {
        None
    };

    let unsupported_ratio = round_div(
        input.unsupported_changed_files as u64 * 100,
        input.total_changed_files as u64,
    )
    .min(100);
    let total_match_items = input
        .matched_changed_function_count
        .saturating_add(input.skipped_change_count);
    let skipped_ratio = if total_match_items > 0 {
        round_div(
            input.skipped_change_count as u64 * 100,
            total_match_items as u64,
        )
        .min(100)
    } else {
        0
    };

    let res_dim = if internal_total_calls == 0
        && input.unsupported_changed_files == 0
        && input.skipped_change_count == 0
    {
        limitations.push(
            "No internal call sites, unsupported files, or skipped changes were observed; ResolutionQuality is marked Unavailable rather than awarding zero risk."
                .to_string(),
        );
        RiskDimensionScore {
            kind: RiskDimensionKind::ResolutionQuality,
            status: EvidenceStatus::Unavailable,
            base_weight: weights.resolution_quality,
            normalized_score: None,
            weighted_contribution: None,
            explanation: format!(
                "No internal call sites observed ({} external call(s) excluded from penalty).",
                ext_calls
            ),
        }
    } else {
        let call_uncertainty = if internal_total_calls > 0 {
            let weighted_unres = (internal_unres_calls as u64) * 100
                + (ambig_calls as u64) * 70
                + (unsup_calls as u64) * 30;
            round_div(weighted_unres, internal_total_calls as u64).min(100)
        } else {
            0
        };
        let res_uncertainty = round_div(
            call_uncertainty * 50 + unsupported_ratio * 35 + skipped_ratio * 15,
            100,
        )
        .min(100) as u8;
        RiskDimensionScore {
            kind: RiskDimensionKind::ResolutionQuality,
            status: EvidenceStatus::Available,
            base_weight: weights.resolution_quality,
            normalized_score: Some(res_uncertainty),
            weighted_contribution: None,
            explanation: format!(
                "{} resolved, {} internal unresolved, {} ambiguous, {} unsupported, {} external (not penalized), {} unsupported file(s), {} skipped.",
                input.resolved_edge_count,
                internal_unres_calls,
                ambig_calls,
                unsup_calls,
                ext_calls,
                input.unsupported_changed_files,
                input.skipped_change_count
            ),
        }
    };

    if internal_unres_calls > 0 {
        limitations.push(format!(
            "{} internal/unclassified unresolved call(s) were not traversed as confirmed dependency edges.",
            internal_unres_calls
        ));
    }
    if ext_calls > 0 {
        limitations.push(format!(
            "{} external package/built-in call(s) were excluded from internal resolution-quality penalties.",
            ext_calls
        ));
    }
    if input.unsupported_changed_files > 0 {
        limitations.push(format!(
            "{} of {} changed file(s) use unsupported languages/file types and were excluded from static analysis.",
            input.unsupported_changed_files, input.total_changed_files
        ));
    }
    if input.skipped_change_count > 0 {
        limitations.push(format!(
            "{} changed function(s) could not be matched to the target graph.",
            input.skipped_change_count
        ));
    }
    limitations.push(
        "Test protection reflects static test-file presence and associated diff activity only — not test execution or code coverage."
            .to_string(),
    );

    // 6. Combine usable dimensions (Available + Partial complexity) with weight renormalization.
    let mut dimensions = vec![dep_dim, complexity_dim, test_dim, res_dim];
    let avail_weight: u64 = dimensions
        .iter()
        .filter(|d| {
            matches!(
                d.status,
                EvidenceStatus::Available | EvidenceStatus::Partial
            )
        })
        .map(|d| u64::from(d.base_weight))
        .sum();
    // Factor availability counts strictly Available weight (Partial does not inflate full availability).
    let strictly_avail_weight: u64 = dimensions
        .iter()
        .filter(|d| d.status == EvidenceStatus::Available)
        .map(|d| u64::from(d.base_weight))
        .sum();
    let factor_availability_pct = if total_weight == 0 {
        0
    } else {
        round_div(strictly_avail_weight * 100, total_weight).min(100) as u8
    };

    let (score, mut category) = if avail_weight < 35 {
        limitations.push(
            "Insufficient evidence weight (<35%) available to produce a meaningful numeric risk score."
                .to_string(),
        );
        (None, RiskCategory::Unknown)
    } else {
        let mut numerator: u64 = 0;
        for d in &mut dimensions {
            if matches!(
                d.status,
                EvidenceStatus::Available | EvidenceStatus::Partial
            ) && let Some(norm) = d.normalized_score
            {
                let term = u64::from(norm) * u64::from(d.base_weight);
                numerator += term;
                d.weighted_contribution = Some(round_div(term, avail_weight).min(100) as u8);
            }
        }
        let s = round_div(numerator, avail_weight).min(100) as u8;
        (Some(s), RiskCategory::from_score(Some(s)))
    };

    // Transparent criticality guardrails so averaging cannot hide severe blast radius.
    let mut guardrail_applied: Option<String> = None;
    let dep_norm_val = dimensions[0].normalized_score;
    let test_norm_val = dimensions[2].normalized_score;
    if score.is_some()
        && let Some(dep_n) = dep_norm_val
    {
        if dep_n == 100
            && test_norm_val.is_some_and(|t| t >= 80)
            && category < RiskCategory::Critical
        {
            category = RiskCategory::Critical;
            let msg = "Guardrail: escalated to CRITICAL because maximum measured dependency impact (100/100) occurred with weak or absent associated test protection (>=80/100)."
                .to_string();
            limitations.push(msg.clone());
            guardrail_applied = Some(msg);
        } else if dep_n >= 85 && category < RiskCategory::High {
            category = RiskCategory::High;
            let msg = format!(
                "Guardrail: escalated to HIGH because measured dependency impact ({dep_n}/100) is severe and must not be masked by averaging."
            );
            limitations.push(msg.clone());
            guardrail_applied = Some(msg);
        }
    }

    // 7. Separate Analysis Confidence calculation (strictly non-external resolution ratio).
    // Denominator for language coverage is total_changed_files; cleanly parsed files
    // exclude any changed file that emitted SyntaxError / ParseError / UnreadableFile.
    let language_coverage_pct = round_div(
        input.analyzed_changed_files as u64 * 100,
        input.total_changed_files as u64,
    )
    .min(100) as u8;
    let clean_changed_files = input
        .analyzed_changed_files
        .saturating_sub(input.changed_files_with_syntax_errors);
    let clean_language_coverage_pct = round_div(
        clean_changed_files as u64 * 100,
        input.total_changed_files as u64,
    )
    .min(100) as u8;
    let res_conf_component = resolution_ratio_pct.unwrap_or(50);
    let match_completeness_pct = if total_match_items > 0 {
        Some(
            round_div(
                input.matched_changed_function_count as u64 * 100,
                total_match_items as u64,
            )
            .min(100) as u8,
        )
    } else {
        None
    };
    let match_conf_component = match_completeness_pct.unwrap_or(50);
    let raw_conf = round_div(
        u64::from(clean_language_coverage_pct) * 30
            + u64::from(factor_availability_pct) * 25
            + u64::from(res_conf_component) * 35
            + u64::from(match_conf_component) * 10,
        100,
    )
    .min(100) as u8;

    let mut conf_reasons = vec![
        format!(
            "Language coverage: {language_coverage_pct}% ({}/{} changed files analyzed).",
            input.analyzed_changed_files, input.total_changed_files
        ),
        format!("Factor availability: {factor_availability_pct}% of configured weight."),
        match resolution_ratio_pct {
            Some(r) => format!(
                "Internal dependency resolution ratio: {r}% ({} resolved of {} non-external call(s); {} external excluded).",
                input.resolved_edge_count, internal_total_calls, ext_calls
            ),
            None => "No non-external call sites were observed in the analyzed snapshot (neutral 50% component).".to_string(),
        },
    ];

    if input.total_files_with_syntax_errors > 0 {
        let msg = format!(
            "Parse/syntax diagnostics: {} changed file(s) ({} total snapshot file(s)) reported SyntaxError/ParseError/UnreadableFile; cleanly parsed changed coverage is {clean_language_coverage_pct}%.",
            input.changed_files_with_syntax_errors, input.total_files_with_syntax_errors
        );
        conf_reasons.push(msg.clone());
        limitations.push(msg);
    }

    let mut band = match raw_conf {
        0 => ConfidenceBand::None,
        1..=44 => ConfidenceBand::Low,
        45..=74 => ConfidenceBand::Medium,
        _ => ConfidenceBand::High,
    };
    let severe_syntax_errors = input.analyzed_changed_files > 0
        && input.changed_files_with_syntax_errors.saturating_mul(4) >= input.analyzed_changed_files;
    if !input.impact_available && band > ConfidenceBand::Low {
        band = ConfidenceBand::Low;
        conf_reasons.push(
            "Confidence capped at LOW because downstream dependency impact could not be measured (no matched graph targets)."
                .to_string(),
        );
    } else if language_coverage_pct < 50 && band > ConfidenceBand::Low {
        band = ConfidenceBand::Low;
        conf_reasons.push(format!(
            "Confidence capped at LOW because language coverage ({language_coverage_pct}%) is below 50% ({}/{} changed files analyzed).",
            input.analyzed_changed_files, input.total_changed_files
        ));
    } else if let Some(r) = resolution_ratio_pct
        && r < 25
        && internal_unres_calls > 0
        && band > ConfidenceBand::Low
    {
        band = ConfidenceBand::Low;
        conf_reasons.push(
            "Confidence capped at LOW because less than 25% of non-external calls resolved statically."
                .to_string(),
        );
    } else if severe_syntax_errors && band > ConfidenceBand::Low {
        band = ConfidenceBand::Low;
        conf_reasons.push(format!(
            "Confidence capped at LOW because {}/{} analyzed changed file(s) had syntax/parse errors.",
            input.changed_files_with_syntax_errors, input.analyzed_changed_files
        ));
    } else if input.total_files_with_syntax_errors > 0 && band > ConfidenceBand::Medium {
        band = ConfidenceBand::Medium;
        conf_reasons.push(
            "Confidence capped at MEDIUM because one or more analyzed snapshot files reported syntax/parse errors."
                .to_string(),
        );
    } else if input.is_partial_coverage && band > ConfidenceBand::Medium {
        band = ConfidenceBand::Medium;
        conf_reasons.push(
            "Confidence capped at MEDIUM because some changed files used unsupported languages."
                .to_string(),
        );
    }

    let confidence = AnalysisConfidence {
        score_pct: raw_conf,
        band,
        language_coverage_pct,
        factor_availability_pct,
        resolution_ratio_pct,
        match_completeness_pct,
        reasons: conf_reasons,
        disclaimer: CONFIDENCE_DISCLAIMER,
    };

    if matches!(category, RiskCategory::Low) && matches!(band, ConfidenceBand::Low) {
        limitations.push(
            "LOW risk with LOW analysis confidence does NOT confirm safety; incomplete dependency resolution left blind spots."
                .to_string(),
        );
    }

    // 8. Directional drivers & evidence-based summary explanation.
    let mut drivers: Vec<RiskDriver> = Vec::new();
    for d in &dimensions {
        let direction = match (d.status, d.normalized_score) {
            (EvidenceStatus::Unavailable, _) => "UNCERTAIN",
            (EvidenceStatus::Available | EvidenceStatus::Partial, Some(n)) if n >= 40 => {
                "INCREASES"
            }
            (EvidenceStatus::Available | EvidenceStatus::Partial, Some(_)) => "DECREASES",
            _ => "UNCERTAIN",
        };
        drivers.push(RiskDriver {
            dimension: d.kind.as_str(),
            direction,
            contribution_pts: d.weighted_contribution,
            explanation: d.explanation.clone(),
        });
    }

    let mut summary_explanation = build_summary_explanation(
        category,
        &confidence,
        input,
        internal_unres_calls,
        ambig_calls,
        unsup_calls,
        ext_calls,
    );
    if let Some(ref g) = guardrail_applied {
        summary_explanation.push(' ');
        summary_explanation.push_str(g);
    }
    let historical_validation = input.historical_validation.clone().unwrap_or_else(|| {
        default_historical_report(
            "Historical validation data was not collected for this run; commit keywords alone cannot establish causal fault links.",
        )
    });

    RiskIntelligenceReport {
        score,
        category,
        guardrail_applied,
        weights,
        confidence,
        dimensions,
        drivers,
        summary_explanation,
        limitations,
        historical_validation,
    }
}

fn unavailable_dimensions(weights: RiskWeights, reason: &str) -> Vec<RiskDimensionScore> {
    vec![
        (
            RiskDimensionKind::DependencyImpact,
            weights.dependency_impact,
        ),
        (
            RiskDimensionKind::ChangeComplexity,
            weights.change_complexity,
        ),
        (RiskDimensionKind::TestProtection, weights.test_protection),
        (
            RiskDimensionKind::ResolutionQuality,
            weights.resolution_quality,
        ),
    ]
    .into_iter()
    .map(|(kind, base_weight)| RiskDimensionScore {
        kind,
        status: EvidenceStatus::Unavailable,
        base_weight,
        normalized_score: None,
        weighted_contribution: None,
        explanation: reason.to_string(),
    })
    .collect()
}

fn default_historical_report(summary: &str) -> HistoricalValidationReport {
    HistoricalValidationReport {
        feasible: false,
        commits_inspected: 0,
        fix_keyword_commits: 0,
        revert_commits: 0,
        truncated: false,
        summary: summary.to_string(),
    }
}

fn build_summary_explanation(
    category: RiskCategory,
    confidence: &AnalysisConfidence,
    input: &RiskIntelligenceInput,
    internal_unres_calls: usize,
    ambig_calls: usize,
    unsup_calls: usize,
    ext_calls: usize,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let label = match category {
        RiskCategory::Unknown => "UNKNOWN Risk",
        RiskCategory::Low => "LOW Risk",
        RiskCategory::Medium => "MEDIUM Risk",
        RiskCategory::High => "HIGH Risk",
        RiskCategory::Critical => "CRITICAL Risk",
    };

    if input.impact_available {
        parts.push(format!(
            "{label}: {} changed function(s) ({} added, {} modified, {} deleted) affected {} downstream caller(s) ({} direct, {} indirect, max depth {} hop(s)).",
            input.added_function_count + input.modified_function_count + input.deleted_function_count,
            input.added_function_count,
            input.modified_function_count,
            input.deleted_function_count,
            input.unique_impacted_count,
            input.direct_impacted_count,
            input.indirect_impacted_count,
            input.max_impact_depth
        ));
    } else {
        parts.push(format!(
            "{label}: {} changed function(s) detected, but downstream dependency impact could not be measured from target-graph matches.",
            input.added_function_count + input.modified_function_count + input.deleted_function_count
        ));
    }

    let has_incomplete_evidence = internal_unres_calls > 0
        || ambig_calls > 0
        || unsup_calls > 0
        || input.is_partial_coverage
        || input.total_files_with_syntax_errors > 0;

    if has_incomplete_evidence {
        let mut details = vec![format!(
            "{internal_unres_calls} internal unresolved, {ambig_calls} ambiguous, {unsup_calls} unsupported, {ext_calls} external call(s) (not penalized)"
        )];
        if input.unsupported_changed_files > 0 {
            details.push(format!(
                "{} unsupported file(s)",
                input.unsupported_changed_files
            ));
        }
        if input.total_files_with_syntax_errors > 0 {
            details.push(format!(
                "{} file(s) with syntax/parse errors ({} changed)",
                input.total_files_with_syntax_errors, input.changed_files_with_syntax_errors
            ));
        }
        parts.push(format!(
            "Analysis confidence is {} ({}%): {}; additional manual review is recommended.",
            confidence.band.as_str(),
            confidence.score_pct,
            details.join("; ")
        ));
    } else if ext_calls > 0 {
        parts.push(format!(
            "Analysis confidence is {} ({}%). {ext_calls} external call(s) excluded from penalty.",
            confidence.band.as_str(),
            confidence.score_pct
        ));
    } else {
        parts.push(format!(
            "Analysis confidence is {} ({}%).",
            confidence.band.as_str(),
            confidence.score_pct
        ));
    }

    parts.join(" ")
}

// ---------------------------------------------------------------------------
// Pure unit tests (no Git repositories, no filesystem I/O)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{CrateConfidence, CrateId, ImplContext};

    fn sym(name: &str, idx: u32) -> SymbolId {
        SymbolId {
            crate_id: CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            file: "src/lib.rs".into(),
            mod_path: Vec::new(),
            impl_context: ImplContext::Free,
            fn_name: name.into(),
            fn_def_index: idx,
        }
    }

    fn all_available(
        impacted: usize,
        depth: usize,
        churn: usize,
        inline: bool,
        integration: Vec<&str>,
        repo_has_tests: bool,
    ) -> ScoringSignals {
        ScoringSignals {
            fan_out: Some(FanOutSignal {
                unique_impacted_count: impacted,
                direct_impacted_count: impacted.min(1),
                indirect_impacted_count: impacted.saturating_sub(1),
            }),
            depth: Some(DepthSignal {
                max_impact_depth: depth,
                witness_caller: if depth > 0 { Some(sym("w", 0)) } else { None },
                witness_path: Vec::new(),
            }),
            churn: Some(ChurnSignal {
                files: vec![FileChurnEntry {
                    file: "src/lib.rs".into(),
                    distinct_commit_count: churn,
                }],
                window_days: CHURN_WINDOW_DAYS,
                commits_inspected: churn.max(1),
                truncated: false,
                status: ChurnStatus::Complete,
            }),
            test_protection: Some(TestProtectionSignal {
                has_inline_tests: inline,
                associated_integration_test_files: integration
                    .into_iter()
                    .map(String::from)
                    .collect(),
                repo_has_tests,
            }),
            summary_facts: RiskSummaryFacts {
                matched_changed_function_count: 1,
                changed_file_count: 1,
                unique_impacted_function_count: impacted,
                max_impact_depth: depth,
                unresolved_call_count: 0,
                skipped_change_count: 0,
            },
        }
    }

    // 1. Individual factor normalization formulas.
    #[test]
    fn individual_factor_normalization() {
        let s = all_available(3, 2, 5, true, vec!["tests/a.rs"], true);
        let r = score_from_signals(&s);
        assert_eq!(r.factors[0].normalized_score, Some(30)); // 3/10 * 100
        assert_eq!(r.factors[1].normalized_score, Some(40)); // 2/5 * 100
        assert_eq!(r.factors[2].normalized_score, Some(25)); // 5/20 * 100
        assert_eq!(r.factors[3].normalized_score, Some(0)); // both tests
    }

    // 2. Fan-out cap at 10.
    #[test]
    fn fan_out_caps_at_10() {
        let at_cap = score_from_signals(&all_available(10, 0, 0, true, vec!["tests/a.rs"], true));
        let over_cap = score_from_signals(&all_available(99, 0, 0, true, vec!["tests/a.rs"], true));
        assert_eq!(at_cap.factors[0].normalized_score, Some(100));
        assert_eq!(over_cap.factors[0].normalized_score, Some(100));
    }

    // 3. Depth cap at 5.
    #[test]
    fn depth_caps_at_5() {
        let at_cap = score_from_signals(&all_available(0, 5, 0, true, vec!["tests/a.rs"], true));
        let over_cap = score_from_signals(&all_available(0, 12, 0, true, vec!["tests/a.rs"], true));
        assert_eq!(at_cap.factors[1].normalized_score, Some(100));
        assert_eq!(over_cap.factors[1].normalized_score, Some(100));
    }

    // 4. Churn cap at 20.
    #[test]
    fn churn_caps_at_20() {
        let at_cap = score_from_signals(&all_available(0, 0, 20, true, vec!["tests/a.rs"], true));
        let over_cap = score_from_signals(&all_available(0, 0, 75, true, vec!["tests/a.rs"], true));
        assert_eq!(at_cap.factors[2].normalized_score, Some(100));
        assert_eq!(over_cap.factors[2].normalized_score, Some(100));
    }

    // 5. All four factors available.
    #[test]
    fn all_four_factors_available_exact_weighted_score() {
        // FanOut=50 (w=35 -> 17.5), Depth=40 (w=25 -> 10), Churn=60 (w=25 -> 15), Test=30 (w=15 -> 4.5)
        // Numerator = 50*35 + 40*25 + 60*25 + 30*15 = 1750 + 1000 + 1500 + 450 = 4700 -> 47
        let s = all_available(5, 2, 12, true, vec![], true);
        let r = score_from_signals(&s);
        assert_eq!(r.data_completeness_pct, 100);
        assert_eq!(r.score, Some(47));
        assert_eq!(r.level, RiskLevel::Moderate);
        assert_eq!(r.factors[0].weighted_contribution, Some(18)); // round_div(1750, 100)
        assert_eq!(r.factors[1].weighted_contribution, Some(10)); // round_div(1000, 100)
        assert_eq!(r.factors[2].weighted_contribution, Some(15)); // round_div(1500, 100)
        assert_eq!(r.factors[3].weighted_contribution, Some(5)); // round_div(450, 100)
    }

    // 6. Missing one factor and weight renormalization.
    #[test]
    fn missing_one_factor_renormalizes_weights() {
        let mut s = all_available(4, 2, 0, true, vec!["tests/a.rs"], true);
        s.churn = None; // weight 25 excluded -> available = 75
        // Numerator = 40*35 + 40*25 + 0*15 = 1400 + 1000 = 2400; 2400/75 = 32
        let r = score_from_signals(&s);
        assert_eq!(r.data_completeness_pct, 75);
        assert_eq!(r.factors[2].status, EvidenceStatus::Unavailable);
        assert_eq!(r.factors[2].normalized_score, None);
        assert_eq!(r.factors[2].weighted_contribution, None);
        assert_eq!(r.score, Some(32));
        assert_eq!(r.level, RiskLevel::Moderate);
    }

    // 7. Partial churn excluded from score and completeness.
    #[test]
    fn partial_churn_excluded_from_score_and_completeness() {
        let mut s = all_available(4, 2, 20, true, vec!["tests/a.rs"], true);
        s.churn.as_mut().unwrap().status = ChurnStatus::Partial;
        s.churn.as_mut().unwrap().truncated = true;
        let r = score_from_signals(&s);
        assert_eq!(r.factors[2].status, EvidenceStatus::Partial);
        assert_eq!(r.factors[2].normalized_score, None);
        assert_eq!(r.factors[2].weighted_contribution, None);
        assert_eq!(r.data_completeness_pct, 75);
        // Same as missing churn: (40*35 + 40*25 + 0*15) / 75 = 32
        assert_eq!(r.score, Some(32));
        assert!(r.caveats.iter().any(|c| c.contains("partial")));
    }

    // 8. Unavailable test discovery excluded from score.
    #[test]
    fn unavailable_test_discovery_excluded_from_score() {
        let mut s = all_available(4, 2, 8, false, vec![], false);
        s.test_protection = None;
        // Available = 35 + 25 + 25 = 85
        // Numerator = 40*35 + 40*25 + 40*25 = 3400; 3400/85 = 40
        let r = score_from_signals(&s);
        assert_eq!(r.data_completeness_pct, 85);
        assert_eq!(r.factors[3].status, EvidenceStatus::Unavailable);
        assert_eq!(r.factors[3].normalized_score, None);
        assert_eq!(r.score, Some(40));
    }

    // 9. No detectable repository tests scores 100 for test protection.
    #[test]
    fn no_detectable_repo_tests_scores_100() {
        let s = all_available(0, 0, 0, false, vec![], false);
        let r = score_from_signals(&s);
        assert_eq!(r.factors[3].status, EvidenceStatus::Available);
        assert_eq!(r.factors[3].nature, SignalNature::Heuristic);
        assert_eq!(r.factors[3].normalized_score, Some(100));
        assert_eq!(r.score, Some(15));
    }

    // 10. Inline-only test protection scores 30.
    #[test]
    fn inline_only_test_protection_scores_30() {
        let s = all_available(0, 0, 0, true, vec![], true);
        let r = score_from_signals(&s);
        assert_eq!(r.factors[3].normalized_score, Some(30));
    }

    // 11. Integration-only test protection scores 40.
    #[test]
    fn integration_only_test_protection_scores_40() {
        let s = all_available(0, 0, 0, false, vec!["tests/integration.rs"], true);
        let r = score_from_signals(&s);
        assert_eq!(r.factors[3].normalized_score, Some(40));
    }

    // 12. Both inline and integration tests score 0.
    #[test]
    fn both_inline_and_integration_tests_score_0() {
        let s = all_available(0, 0, 0, true, vec!["tests/integration.rs"], true);
        let r = score_from_signals(&s);
        assert_eq!(r.factors[3].normalized_score, Some(0));
        assert_eq!(r.score, Some(0));
        assert_eq!(r.level, RiskLevel::Low);
    }

    // 13. No available factors gives Unknown and None (never Low).
    #[test]
    fn no_available_factors_gives_unknown() {
        let s = ScoringSignals {
            fan_out: None,
            depth: None,
            churn: None,
            test_protection: None,
            summary_facts: RiskSummaryFacts {
                matched_changed_function_count: 0,
                changed_file_count: 0,
                unique_impacted_function_count: 0,
                max_impact_depth: 0,
                unresolved_call_count: 4,
                skipped_change_count: 2,
            },
        };
        let r = score_from_signals(&s);
        assert_eq!(r.score, None);
        assert_eq!(r.level, RiskLevel::Unknown);
        assert_eq!(r.data_completeness_pct, 0);
        assert!(r.caveats.iter().any(|c| c.contains("4 unresolved")));
        assert!(r.caveats.iter().any(|c| c.contains("2 skipped")));
    }

    // 14. Every risk-band boundary: 24, 25, 49, 50, 74, 75.
    #[test]
    fn risk_level_exact_boundaries() {
        assert_eq!(RiskLevel::from_score(None), RiskLevel::Unknown);
        assert_eq!(RiskLevel::from_score(Some(0)), RiskLevel::Low);
        assert_eq!(RiskLevel::from_score(Some(24)), RiskLevel::Low);
        assert_eq!(RiskLevel::from_score(Some(25)), RiskLevel::Moderate);
        assert_eq!(RiskLevel::from_score(Some(49)), RiskLevel::Moderate);
        assert_eq!(RiskLevel::from_score(Some(50)), RiskLevel::High);
        assert_eq!(RiskLevel::from_score(Some(74)), RiskLevel::High);
        assert_eq!(RiskLevel::from_score(Some(75)), RiskLevel::Critical);
        assert_eq!(RiskLevel::from_score(Some(100)), RiskLevel::Critical);
    }

    // 15. Deterministic output for identical inputs.
    #[test]
    fn deterministic_output_for_identical_inputs() {
        let s = all_available(6, 3, 14, false, vec!["tests/b.rs", "tests/a.rs"], true);
        let r1 = score_from_signals(&s);
        let r2 = score_from_signals(&s);
        assert_eq!(r1, r2);
    }

    // 16. Stable canonical factor and caveat ordering.
    #[test]
    fn stable_factor_and_caveat_ordering() {
        let mut s = all_available(2, 1, 5, false, vec!["tests/z.rs", "tests/a.rs"], true);
        s.churn.as_mut().unwrap().status = ChurnStatus::Partial;
        s.test_protection = None;
        s.summary_facts.unresolved_call_count = 3;
        s.summary_facts.skipped_change_count = 1;

        let r = score_from_signals(&s);
        let kinds: Vec<RiskFactorKind> = r.factors.iter().map(|f| f.kind).collect();
        assert_eq!(
            kinds,
            vec![
                RiskFactorKind::DependencyFanOut,
                RiskFactorKind::ImpactDepth,
                RiskFactorKind::CodeChurn,
                RiskFactorKind::TestProtection,
            ]
        );
        // Churn (Partial) caveat appears before TestProtection (Unavailable) caveat.
        let churn_idx = r
            .caveats
            .iter()
            .position(|c| c.contains("CodeChurn"))
            .unwrap();
        let test_idx = r
            .caveats
            .iter()
            .position(|c| c.contains("TestProtection"))
            .unwrap();
        assert!(churn_idx < test_idx);
    }

    // 17. Scores always remain within 0..=100.
    #[test]
    fn scores_stay_within_0_to_100() {
        let min = score_from_signals(&all_available(0, 0, 0, true, vec!["tests/a.rs"], true));
        let max = score_from_signals(&all_available(1000, 1000, 1000, false, vec![], false));
        assert_eq!(min.score, Some(0));
        assert_eq!(max.score, Some(100));
        assert!(min.score.unwrap() <= 100);
        assert!(max.score.unwrap() <= 100);
    }

    // 18. Data completeness always remains within 0..=100.
    #[test]
    fn data_completeness_stays_within_0_to_100() {
        let none = score_from_signals(&ScoringSignals {
            fan_out: None,
            depth: None,
            churn: None,
            test_protection: None,
            summary_facts: RiskSummaryFacts {
                matched_changed_function_count: 0,
                changed_file_count: 0,
                unique_impacted_function_count: 0,
                max_impact_depth: 0,
                unresolved_call_count: 0,
                skipped_change_count: 0,
            },
        });
        let full = score_from_signals(&all_available(1, 1, 1, true, vec![], true));
        assert_eq!(none.data_completeness_pct, 0);
        assert_eq!(full.data_completeness_pct, 100);
    }

    // Extra: repo has tests, none matched -> 75.
    #[test]
    fn repo_has_tests_no_association_scores_75() {
        let s = all_available(0, 0, 0, false, vec![], true);
        let r = score_from_signals(&s);
        assert_eq!(r.factors[3].normalized_score, Some(75));
    }

    // Extra: churn duplicates deduplicated & max kept.
    #[test]
    fn churn_deduplicates_files_and_uses_max() {
        let mut s = all_available(0, 0, 0, true, vec!["tests/a.rs"], true);
        s.churn = Some(ChurnSignal {
            files: vec![
                FileChurnEntry {
                    file: "src/b.rs".into(),
                    distinct_commit_count: 10,
                },
                FileChurnEntry {
                    file: "src/a.rs".into(),
                    distinct_commit_count: 4,
                },
                FileChurnEntry {
                    file: "src/b.rs".into(),
                    distinct_commit_count: 14,
                },
            ],
            window_days: 90,
            commits_inspected: 20,
            truncated: false,
            status: ChurnStatus::Complete,
        });
        let r = score_from_signals(&s);
        assert_eq!(r.factors[2].evidence.len(), 2);
        // Max is 14 -> 14/20 * 100 = 70
        assert_eq!(r.factors[2].normalized_score, Some(70));
    }

    // -----------------------------------------------------------------------
    // Advanced Risk Intelligence Engine (v2) tests
    // -----------------------------------------------------------------------

    fn base_v2() -> RiskIntelligenceInput {
        RiskIntelligenceInput {
            has_any_changes: true,
            total_changed_files: 1,
            analyzed_changed_files: 1,
            unsupported_changed_files: 0,
            is_partial_coverage: false,
            no_supported_files: false,
            changed_files_with_syntax_errors: 0,
            total_files_with_syntax_errors: 0,
            impact_available: true,
            direct_impacted_count: 0,
            indirect_impacted_count: 0,
            unique_impacted_count: 0,
            max_impact_depth: 0,
            important_path_count: 0,
            added_function_count: 1,
            modified_function_count: 0,
            deleted_function_count: 0,
            changed_lines_added: 5,
            changed_lines_deleted: 0,
            matched_changed_function_count: 1,
            skipped_change_count: 0,
            max_file_churn_90d: Some(1),
            churn_complete: true,
            public_api_change_count: None,
            test_signal_available: true,
            repo_has_tests: true,
            has_inline_tests: true,
            associated_test_file_count: 1,
            changed_test_file_count: 1,
            unrelated_changed_test_file_count: 0,
            per_file_test_protection: None,
            resolved_edge_count: 10,
            unresolved_call_count: 0,
            ambiguous_call_count: 0,
            unsupported_call_count: 0,
            external_call_count: 0,
            internal_unresolved_call_count: 0,
            historical_validation: None,
        }
    }

    #[test]
    fn v2_low_impact_change_with_tests_changed_scores_low_high_confidence() {
        let r = assess_risk_intelligence(&base_v2(), RiskWeights::default());
        assert_eq!(r.category, RiskCategory::Low);
        assert!(r.score.unwrap() <= 10, "got {:?}", r.score);
        assert_eq!(r.confidence.band, ConfidenceBand::High);
        assert_eq!(r.confidence.score_pct, 100);
        assert!(r.summary_explanation.contains("LOW Risk"));
    }

    #[test]
    fn v2_high_impact_and_deep_chain_raise_risk_without_double_counting() {
        let mut linear = base_v2();
        linear.direct_impacted_count = 1;
        linear.indirect_impacted_count = 1;
        linear.unique_impacted_count = 2;
        linear.max_impact_depth = 2;
        linear.important_path_count = 2;

        let mut wide = base_v2();
        wide.direct_impacted_count = 6;
        wide.indirect_impacted_count = 12;
        wide.unique_impacted_count = 18;
        wide.max_impact_depth = 5;
        wide.important_path_count = 10;
        wide.modified_function_count = 4;
        wide.deleted_function_count = 2;
        wide.max_file_churn_90d = Some(15);
        wide.changed_test_file_count = 0;
        wide.associated_test_file_count = 0;
        wide.has_inline_tests = false;

        let r_linear = assess_risk_intelligence(&linear, RiskWeights::default());
        let r_wide = assess_risk_intelligence(&wide, RiskWeights::default());
        assert!(
            r_linear.score.unwrap() < 25,
            "small 2-hop change should stay LOW: {r_linear:?}"
        );
        assert!(
            matches!(r_wide.category, RiskCategory::High | RiskCategory::Critical),
            "wide deep change with deletions and no tests must be HIGH/CRITICAL: {r_wide:?}"
        );
        assert!(r_wide.score.unwrap() > r_linear.score.unwrap() + 40);
    }

    #[test]
    fn v2_deleted_functions_and_no_tests_increase_risk_honestly() {
        let mut inp = base_v2();
        inp.deleted_function_count = 5;
        inp.modified_function_count = 2;
        inp.repo_has_tests = false;
        inp.has_inline_tests = false;
        inp.associated_test_file_count = 0;
        inp.changed_test_file_count = 0;

        let r = assess_risk_intelligence(&inp, RiskWeights::default());
        assert!(
            r.score.unwrap() >= 30,
            "deletions + no tests should increase risk: {r:?}"
        );
        let test_dim = r
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::TestProtection)
            .unwrap();
        assert_eq!(test_dim.normalized_score, Some(100));
        assert!(!test_dim.explanation.contains("coverage is 0%"));
    }

    #[test]
    fn v2_incomplete_resolution_caps_confidence_and_adds_warning() {
        let mut inp = base_v2();
        inp.resolved_edge_count = 10;
        inp.unresolved_call_count = 200; // <5% resolved
        let r = assess_risk_intelligence(&inp, RiskWeights::default());
        assert_eq!(r.confidence.band, ConfidenceBand::Low);
        assert!(r.limitations.iter().any(|l| l.contains("unresolved")));
        assert!(r.summary_explanation.contains("manual review"));
    }

    #[test]
    fn v2_unsupported_only_and_empty_changes_return_unknown_and_none_confidence() {
        let mut empty = base_v2();
        empty.has_any_changes = false;
        empty.total_changed_files = 0;
        let r_empty = assess_risk_intelligence(&empty, RiskWeights::default());
        assert_eq!(r_empty.category, RiskCategory::Unknown);
        assert_eq!(r_empty.score, None);
        assert_eq!(r_empty.confidence.band, ConfidenceBand::None);

        let mut unsup = base_v2();
        unsup.analyzed_changed_files = 0;
        unsup.unsupported_changed_files = 4;
        unsup.total_changed_files = 4;
        unsup.no_supported_files = true;
        let r_unsup = assess_risk_intelligence(&unsup, RiskWeights::default());
        assert_eq!(r_unsup.category, RiskCategory::Unknown);
        assert_eq!(r_unsup.score, None);
        assert_eq!(r_unsup.confidence.band, ConfidenceBand::None);
    }

    #[test]
    fn v2_insufficient_available_weights_returns_unknown() {
        let mut inp = base_v2();
        inp.impact_available = false;
        inp.test_signal_available = false;
        let tiny_weights = RiskWeights {
            dependency_impact: 40,
            change_complexity: 15,
            test_protection: 30,
            resolution_quality: 15,
        };
        let r = assess_risk_intelligence(&inp, tiny_weights);
        assert_eq!(r.category, RiskCategory::Unknown);
        assert_eq!(r.score, None);
        assert!(r.limitations.iter().any(|l| l.contains("<35%")));
    }

    #[test]
    fn v2_partial_coverage_caps_confidence_at_medium_and_is_deterministic() {
        let mut inp = base_v2();
        inp.total_changed_files = 10;
        inp.analyzed_changed_files = 9;
        inp.unsupported_changed_files = 1;
        inp.is_partial_coverage = true;
        let r1 = assess_risk_intelligence(&inp, RiskWeights::default());
        let r2 = assess_risk_intelligence(&inp, RiskWeights::default());
        assert_eq!(r1, r2);
        assert_eq!(r1.confidence.band, ConfidenceBand::Medium);
        assert_eq!(r1.confidence.language_coverage_pct, 90);
        assert!(!r1.historical_validation.feasible);
    }

    #[test]
    fn v2_changed_tests_reduce_test_protection_risk_vs_unchanged_tests() {
        let mut unchanged = base_v2();
        unchanged.changed_test_file_count = 0;
        let r_changed = assess_risk_intelligence(&base_v2(), RiskWeights::default());
        let r_unchanged = assess_risk_intelligence(&unchanged, RiskWeights::default());
        let t_changed = r_changed
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::TestProtection)
            .unwrap()
            .normalized_score
            .unwrap();
        let t_unchanged = r_unchanged
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::TestProtection)
            .unwrap()
            .normalized_score
            .unwrap();
        assert!(t_changed < t_unchanged);
    }

    // -----------------------------------------------------------------------
    // Phase 3 Accuracy Audit Regression & Labeled Validation Harness
    // -----------------------------------------------------------------------

    #[test]
    fn v2_external_calls_are_not_penalized_as_internal_unresolved() {
        let mut ext_heavy = base_v2();
        ext_heavy.resolved_edge_count = 8;
        ext_heavy.external_call_count = 120;
        ext_heavy.unresolved_call_count = 120;
        ext_heavy.internal_unresolved_call_count = 0;
        ext_heavy.ambiguous_call_count = 0;
        ext_heavy.unsupported_call_count = 0;

        let r = assess_risk_intelligence(&ext_heavy, RiskWeights::default());
        assert_eq!(r.confidence.resolution_ratio_pct, Some(100));
        assert_eq!(r.confidence.band, ConfidenceBand::High);
        let res_dim = r
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::ResolutionQuality)
            .unwrap();
        assert_eq!(res_dim.normalized_score, Some(0));
        assert!(res_dim.explanation.contains("120 external"));
    }

    #[test]
    fn v2_unrelated_changed_test_files_do_not_reduce_test_protection_risk() {
        let mut unrelated = base_v2();
        unrelated.has_inline_tests = false;
        unrelated.associated_test_file_count = 0;
        unrelated.changed_test_file_count = 0;
        unrelated.unrelated_changed_test_file_count = 3;

        let r = assess_risk_intelligence(&unrelated, RiskWeights::default());
        let test_dim = r
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::TestProtection)
            .unwrap();
        assert_eq!(test_dim.normalized_score, Some(80));
        assert!(test_dim.explanation.contains("3 unrelated test file(s)"));
    }

    #[test]
    fn v2_static_test_presence_uses_nonzero_floor_10() {
        let r = assess_risk_intelligence(&base_v2(), RiskWeights::default());
        let test_dim = r
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::TestProtection)
            .unwrap();
        assert_eq!(test_dim.normalized_score, Some(10));
        assert!(test_dim.explanation.contains("no runtime coverage"));
    }

    #[test]
    fn v2_criticality_guardrail_prevents_averaging_from_hiding_severe_blast_radius() {
        let mut severe = base_v2();
        severe.direct_impacted_count = 10;
        severe.indirect_impacted_count = 10;
        severe.unique_impacted_count = 20;
        severe.max_impact_depth = 5;
        severe.important_path_count = 20;
        // Everything else low so raw weighted average stays ~37 (MEDIUM).
        severe.added_function_count = 0;
        severe.modified_function_count = 1;
        severe.deleted_function_count = 0;
        severe.changed_lines_added = 2;
        severe.changed_lines_deleted = 2;
        severe.max_file_churn_90d = Some(1);

        let r = assess_risk_intelligence(&severe, RiskWeights::default());
        assert!(
            r.score.unwrap() < 50,
            "raw average should stay <50: {:?}",
            r.score
        );
        assert_eq!(r.category, RiskCategory::High);
        assert!(r.guardrail_applied.is_some());

        // With weak test protection (>=80), maximum impact escalates to CRITICAL.
        severe.has_inline_tests = false;
        severe.associated_test_file_count = 0;
        severe.changed_test_file_count = 0;
        let r_crit = assess_risk_intelligence(&severe, RiskWeights::default());
        assert_eq!(r_crit.category, RiskCategory::Critical);
        assert!(
            r_crit
                .guardrail_applied
                .as_deref()
                .unwrap()
                .contains("CRITICAL")
        );
    }

    #[test]
    fn v2_large_diff_with_limited_actual_impact_does_not_inflate_to_critical() {
        let mut large_isolated = base_v2();
        large_isolated.changed_lines_added = 2500;
        large_isolated.changed_lines_deleted = 400;
        large_isolated.added_function_count = 10;
        large_isolated.modified_function_count = 2;
        large_isolated.deleted_function_count = 0;
        large_isolated.direct_impacted_count = 0;
        large_isolated.indirect_impacted_count = 0;
        large_isolated.unique_impacted_count = 0;
        large_isolated.max_impact_depth = 0;

        let r = assess_risk_intelligence(&large_isolated, RiskWeights::default());
        assert!(
            matches!(r.category, RiskCategory::Low | RiskCategory::Medium),
            "large isolated diff should not be HIGH/CRITICAL: {r:?}"
        );
    }

    #[test]
    fn v2_unavailable_impact_caps_confidence_at_low() {
        let mut no_impact = base_v2();
        no_impact.impact_available = false;
        no_impact.matched_changed_function_count = 0;
        no_impact.skipped_change_count = 1;

        let r = assess_risk_intelligence(&no_impact, RiskWeights::default());
        assert_eq!(r.confidence.band, ConfidenceBand::Low);
        assert!(
            r.confidence
                .reasons
                .iter()
                .any(|s| s.contains("no matched graph targets"))
        );
    }

    #[test]
    fn v2_partial_churn_marks_complexity_partial_and_lowers_availability() {
        let mut inp = base_v2();
        inp.churn_complete = false;
        inp.max_file_churn_90d = None;

        let r = assess_risk_intelligence(&inp, RiskWeights::default());
        let c_dim = r
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::ChangeComplexity)
            .unwrap();
        assert_eq!(c_dim.status, EvidenceStatus::Partial);
        assert_eq!(r.confidence.factor_availability_pct, 80);
    }

    #[test]
    fn v2_zero_internal_calls_marks_resolution_quality_unavailable() {
        let mut inp = base_v2();
        inp.resolved_edge_count = 0;
        inp.unresolved_call_count = 0;
        inp.external_call_count = 15;
        inp.internal_unresolved_call_count = 0;
        inp.unsupported_changed_files = 0;
        inp.skipped_change_count = 0;

        let r = assess_risk_intelligence(&inp, RiskWeights::default());
        let res_dim = r
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::ResolutionQuality)
            .unwrap();
        assert_eq!(res_dim.status, EvidenceStatus::Unavailable);
        assert_eq!(res_dim.normalized_score, None);
    }

    #[test]
    fn v2_labeled_validation_scenarios_match_expected_risk_bands() {
        struct LabeledCase {
            name: &'static str,
            input: RiskIntelligenceInput,
            allowed: &'static [RiskCategory],
            max_conf: ConfidenceBand,
        }

        let cases = vec![
            LabeledCase {
                name: "small_low_impact_tested",
                input: base_v2(),
                allowed: &[RiskCategory::Low],
                max_conf: ConfidenceBand::High,
            },
            LabeledCase {
                name: "many_callers_tested_guardrail_high",
                input: {
                    let mut x = base_v2();
                    x.direct_impacted_count = 8;
                    x.indirect_impacted_count = 12;
                    x.unique_impacted_count = 20;
                    x.max_impact_depth = 5;
                    x
                },
                allowed: &[RiskCategory::High, RiskCategory::Critical],
                max_conf: ConfidenceBand::High,
            },
            LabeledCase {
                name: "poor_tests_with_deletions",
                input: {
                    let mut x = base_v2();
                    x.deleted_function_count = 4;
                    x.modified_function_count = 2;
                    x.changed_lines_deleted = 80;
                    x.repo_has_tests = false;
                    x.has_inline_tests = false;
                    x.associated_test_file_count = 0;
                    x.changed_test_file_count = 0;
                    x
                },
                allowed: &[RiskCategory::Medium, RiskCategory::High],
                max_conf: ConfidenceBand::High,
            },
            LabeledCase {
                name: "incomplete_internal_resolution_caps_confidence",
                input: {
                    let mut x = base_v2();
                    x.resolved_edge_count = 5;
                    x.internal_unresolved_call_count = 95;
                    x.unresolved_call_count = 95;
                    x
                },
                // Small, tested change with 0 measured callers stays LOW risk,
                // while confidence is capped at LOW with an explicit blind-spot warning.
                allowed: &[RiskCategory::Low],
                max_conf: ConfidenceBand::Low,
            },
            LabeledCase {
                name: "external_library_heavy_low_risk",
                input: {
                    let mut x = base_v2();
                    x.resolved_edge_count = 12;
                    x.external_call_count = 200;
                    x.unresolved_call_count = 200;
                    x.internal_unresolved_call_count = 0;
                    x
                },
                allowed: &[RiskCategory::Low],
                max_conf: ConfidenceBand::High,
            },
            LabeledCase {
                name: "unsupported_only_unknown_risk",
                input: {
                    let mut x = base_v2();
                    x.analyzed_changed_files = 0;
                    x.unsupported_changed_files = 3;
                    x.total_changed_files = 3;
                    x.no_supported_files = true;
                    x
                },
                allowed: &[RiskCategory::Unknown],
                max_conf: ConfidenceBand::None,
            },
        ];

        for case in cases {
            let r = assess_risk_intelligence(&case.input, RiskWeights::default());
            assert!(
                case.allowed.contains(&r.category),
                "case '{}' produced {:?} (score {:?}), expected one of {:?}",
                case.name,
                r.category,
                r.score,
                case.allowed
            );
            assert!(
                r.confidence.band <= case.max_conf,
                "case '{}' produced confidence {:?}, expected <= {:?}",
                case.name,
                r.confidence.band,
                case.max_conf
            );
        }
    }

    // -----------------------------------------------------------------------
    // Phase 4.1 Remediation Regression Tests
    // -----------------------------------------------------------------------

    #[test]
    fn p41_per_file_test_protection_prevents_large_mixed_diff_distortion() {
        let mut inp = base_v2();
        inp.total_changed_files = 20;
        inp.analyzed_changed_files = 20;
        inp.per_file_test_protection = Some(PerFileTestProtection {
            total_production_files: 20,
            files_with_assoc_tests_changed: 2, // 2 × 10 = 20
            files_with_static_tests_only: 3,   // 3 × 60 = 180
            files_without_detected_tests: 15,  // 15 × 80 = 1200 -> mean = 1400/20 = 70
            aggregated_risk_score: 70,
            repo_has_tests: true,
        });

        let r = assess_risk_intelligence(&inp, RiskWeights::default());
        let test_dim = r
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::TestProtection)
            .unwrap();
        assert_eq!(test_dim.normalized_score, Some(70));
        assert!(
            test_dim
                .explanation
                .contains("Per-file aggregation across 20 changed production file(s)")
        );
    }

    #[test]
    fn p41_test_only_diff_marks_per_file_test_protection_unavailable() {
        let mut inp = base_v2();
        inp.per_file_test_protection = Some(PerFileTestProtection {
            total_production_files: 0,
            files_with_assoc_tests_changed: 0,
            files_with_static_tests_only: 0,
            files_without_detected_tests: 0,
            aggregated_risk_score: 0,
            repo_has_tests: true,
        });

        let r = assess_risk_intelligence(&inp, RiskWeights::default());
        let test_dim = r
            .dimensions
            .iter()
            .find(|d| d.kind == RiskDimensionKind::TestProtection)
            .unwrap();
        assert_eq!(test_dim.status, EvidenceStatus::Unavailable);
        assert_eq!(test_dim.normalized_score, None);
    }

    #[test]
    fn p41_summary_explanation_reconciles_internal_unsupported_and_external_calls() {
        let mut fg = base_v2();
        fg.total_changed_files = 107;
        fg.analyzed_changed_files = 50;
        fg.unsupported_changed_files = 57;
        fg.is_partial_coverage = true;
        fg.resolved_edge_count = 895;
        fg.ambiguous_call_count = 0;
        fg.unsupported_call_count = 2;
        fg.external_call_count = 768;
        fg.internal_unresolved_call_count = 1954;
        fg.unresolved_call_count = 2722;

        let r = assess_risk_intelligence(&fg, RiskWeights::default());
        assert!(
            r.summary_explanation.contains("1954 internal unresolved"),
            "summary must report internal unresolved separately: {}",
            r.summary_explanation
        );
        assert!(
            r.summary_explanation.contains("2 unsupported"),
            "summary must report unsupported separately: {}",
            r.summary_explanation
        );
        assert!(
            r.summary_explanation.contains("768 external call(s)"),
            "summary must report external separately: {}",
            r.summary_explanation
        );
        assert!(
            !r.summary_explanation.contains("2722"),
            "summary must not collapse external + internal unresolved: {}",
            r.summary_explanation
        );
    }

    #[test]
    fn p41_language_coverage_caps_confidence_at_49_vs_50_vs_51() {
        let make = |analyzed: usize, total: usize| {
            let mut x = base_v2();
            x.total_changed_files = total;
            x.analyzed_changed_files = analyzed;
            x.unsupported_changed_files = total - analyzed;
            x.is_partial_coverage = analyzed < total;
            x
        };

        let r49 = assess_risk_intelligence(&make(49, 100), RiskWeights::default());
        assert_eq!(r49.confidence.language_coverage_pct, 49);
        assert_eq!(r49.confidence.band, ConfidenceBand::Low);
        assert!(
            r49.confidence
                .reasons
                .iter()
                .any(|s| s.contains("below 50%"))
        );

        let r50 = assess_risk_intelligence(&make(50, 100), RiskWeights::default());
        assert_eq!(r50.confidence.language_coverage_pct, 50);
        assert_eq!(r50.confidence.band, ConfidenceBand::Medium);

        let r51 = assess_risk_intelligence(&make(51, 100), RiskWeights::default());
        assert_eq!(r51.confidence.language_coverage_pct, 51);
        assert_eq!(r51.confidence.band, ConfidenceBand::Medium);
    }

    #[test]
    fn p41_syntax_error_diagnostics_lower_confidence_and_cap_band() {
        let mut mild = base_v2();
        mild.total_changed_files = 10;
        mild.analyzed_changed_files = 10;
        mild.changed_files_with_syntax_errors = 1; // 10% < 25% -> cap MEDIUM
        mild.total_files_with_syntax_errors = 1;
        let r_mild = assess_risk_intelligence(&mild, RiskWeights::default());
        let r_clean = assess_risk_intelligence(&base_v2(), RiskWeights::default());
        assert!(r_mild.confidence.score_pct < r_clean.confidence.score_pct);
        assert_eq!(r_mild.confidence.band, ConfidenceBand::Medium);
        assert!(
            r_mild
                .summary_explanation
                .contains("1 file(s) with syntax/parse errors (1 changed)")
        );

        let mut severe = base_v2();
        severe.total_changed_files = 20;
        severe.analyzed_changed_files = 20;
        severe.changed_files_with_syntax_errors = 9; // 45% >= 25% -> cap LOW
        severe.total_files_with_syntax_errors = 9;
        let r_severe = assess_risk_intelligence(&severe, RiskWeights::default());
        assert_eq!(r_severe.confidence.band, ConfidenceBand::Low);
        assert!(
            r_severe
                .confidence
                .reasons
                .iter()
                .any(|s| s.contains("syntax/parse errors"))
        );
    }
}
