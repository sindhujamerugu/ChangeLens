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
            "No detectable Rust tests found in repository (heuristic score 100; not proof of zero external testing).",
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
}
