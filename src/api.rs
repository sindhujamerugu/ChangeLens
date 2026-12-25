//! Axum REST API layer exposing the shared ChangeLens [`pipeline`].
//!
//! Endpoints:
//! - `GET /health` — server health and application version.
//! - `POST /api/analyze` — commit-based change, impact, and risk analysis.

use crate::git::{ChurnStatus, DiffStatus, LineRange};
use crate::graph::{FileOwnership, ModuleDiagnostic};
use crate::impact::{CallStep, DiffSide, ImpactedFunction, MatchResult, SkippedChanged};
use crate::parser::{CallKind, CrateConfidence, ImplContext, ModuleResolutionStatus, SymbolId};
use crate::pipeline::{self, AnalysisError, AnalysisReport, AnalyzeRequest, FunctionChangeKind};
use crate::scorer::{
    EvidenceStatus, RiskAssessment, RiskEvidence, RiskFactor, RiskLevel, SignalNature,
};
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Maximum accepted JSON request body size (64 KiB).
pub const MAX_REQUEST_BODY_BYTES: usize = 64 * 1024;

/// Default maximum number of concurrent analysis tasks.
pub const DEFAULT_MAX_CONCURRENCY: usize = 4;

/// Shared server state. Holds only immutable configuration and a concurrency limiter.
#[derive(Clone)]
pub struct AppState {
    concurrency_limit: Arc<Semaphore>,
}

impl AppState {
    pub fn new(max_concurrency: usize) -> Self {
        let limit = max_concurrency.max(1);
        AppState {
            concurrency_limit: Arc::new(Semaphore::new(limit)),
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_CONCURRENCY)
    }
}

/// Build the Axum [`Router`] for both the server binary and integration tests.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .route("/api/analyze", post(analyze_handler))
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .with_state(state)
}

// ---------------------------------------------------------------------------
// Request & error DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct AnalyzeApiRequest {
    pub repo_path: String,
    pub base_ref: String,
    pub target_ref: String,
    #[serde(default = "default_true")]
    pub include_graph: bool,
    #[serde(default = "default_true")]
    pub include_risk: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ErrorResponse {
    pub error: ErrorBody,
}

#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub code: &'static str,
    pub message: String,
}

impl ErrorResponse {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        ErrorResponse {
            error: ErrorBody {
                code,
                message: message.into(),
            },
        }
    }
}

fn error_response(status: StatusCode, code: &'static str, message: impl Into<String>) -> Response {
    (status, Json(ErrorResponse::new(code, message))).into_response()
}

fn map_analysis_error(err: AnalysisError) -> Response {
    match err {
        AnalysisError::InvalidRequest(msg) => {
            error_response(StatusCode::BAD_REQUEST, "INVALID_REQUEST", msg)
        }
        AnalysisError::InvalidRepoPath(msg) => {
            error_response(StatusCode::BAD_REQUEST, "INVALID_REPO_PATH", msg)
        }
        AnalysisError::InvalidRef(msg) => {
            error_response(StatusCode::NOT_FOUND, "INVALID_GIT_REF", msg)
        }
        AnalysisError::MissingGitObject(msg) => {
            error_response(StatusCode::NOT_FOUND, "MISSING_GIT_OBJECT", msg)
        }
        AnalysisError::Internal(_) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ANALYSIS_ERROR",
            "An internal error occurred while analyzing the repository.",
        ),
    }
}

// ---------------------------------------------------------------------------
// Response DTOs (stable serde representation; no fabricated fields)
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct AnalyzeApiResponse {
    pub metadata: MetadataDto,
    pub changed_files: Vec<ChangedFileDto>,
    pub changed_functions: Vec<ChangedFunctionDto>,
    pub graph_stats: Option<GraphStatsDto>,
    pub matched_changed_functions: Vec<MatchedChangedFunctionDto>,
    pub directly_impacted: Vec<ImpactedFunctionDto>,
    pub indirectly_impacted: Vec<ImpactedFunctionDto>,
    pub unresolved_calls: Vec<UnresolvedCallDto>,
    pub skipped_changes: Vec<SkippedChangeDto>,
    pub module_diagnostics: Vec<ModuleDiagnosticDto>,
    pub risk_assessment: Option<RiskAssessmentDto>,
    pub caveats: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct MetadataDto {
    pub version: &'static str,
    pub repo_path: String,
    pub base_ref: String,
    pub target_ref: String,
    pub snapshot_ref: Option<String>,
    pub any_changed_files: bool,
    pub total_changed_functions: usize,
    pub files_with_function_hits: usize,
}

#[derive(Debug, Serialize)]
pub struct LineRangeDto {
    pub start: u32,
    pub end: u32,
}

impl From<&LineRange> for LineRangeDto {
    fn from(r: &LineRange) -> Self {
        LineRangeDto {
            start: r.start,
            end: r.end,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ChangedFileDto {
    pub old_path: String,
    pub new_path: String,
    pub status: &'static str,
    pub old_ranges: Vec<LineRangeDto>,
    pub new_ranges: Vec<LineRangeDto>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ChangedFunctionDto {
    pub file: String,
    pub name: String,
    pub change_kind: &'static str,
}

#[derive(Debug, Serialize)]
pub struct GraphStatsDto {
    pub crate_root_count: usize,
    pub node_count: usize,
    pub edge_count: usize,
    pub unresolved_call_count: usize,
    pub skipped_change_count: usize,
}

#[derive(Debug, Serialize)]
pub struct SymbolIdDto {
    pub display: String,
    pub crate_root_file: String,
    pub crate_confidence: &'static str,
    pub file: String,
    pub mod_path: Vec<String>,
    pub impl_context: String,
    pub fn_name: String,
    pub fn_def_index: u32,
}

impl From<&SymbolId> for SymbolIdDto {
    fn from(id: &SymbolId) -> Self {
        let impl_context = match &id.impl_context {
            ImplContext::Free => "Free".to_string(),
            ImplContext::Inherent(ty) => format!("Inherent({ty})"),
            ImplContext::TraitImpl {
                trait_repr,
                type_repr,
            } => format!("TraitImpl({trait_repr} for {type_repr})"),
        };
        let crate_confidence = if id.crate_id.is_unowned_sentinel() {
            "Unowned"
        } else {
            match id.crate_id.confidence {
                CrateConfidence::Conventional => "Conventional",
                CrateConfidence::Heuristic => "Heuristic",
            }
        };
        SymbolIdDto {
            display: pipeline::format_symbol(id),
            crate_root_file: id.crate_id.root_file.clone(),
            crate_confidence,
            file: id.file.clone(),
            mod_path: id.mod_path.clone(),
            impl_context,
            fn_name: id.fn_name.clone(),
            fn_def_index: id.fn_def_index,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct CallSiteDto {
    pub file: String,
    pub start_line: u32,
    pub start_col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

#[derive(Debug, Serialize)]
pub struct CallStepDto {
    pub caller: SymbolIdDto,
    pub call_site: CallSiteDto,
}

impl From<&CallStep> for CallStepDto {
    fn from(s: &CallStep) -> Self {
        CallStepDto {
            caller: SymbolIdDto::from(&s.caller_id),
            call_site: CallSiteDto {
                file: s.call_site_file.clone(),
                start_line: s.call_site_start_line,
                start_col: s.call_site_start_col,
                end_line: s.call_site_end_line,
                end_col: s.call_site_end_col,
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct MatchedChangedFunctionDto {
    pub file: String,
    pub fn_name: String,
    pub start_line: u32,
    pub end_line: u32,
    pub ownership: &'static str,
    pub match_status: &'static str,
    pub matched_symbol: Option<SymbolIdDto>,
    pub candidates: Vec<SymbolIdDto>,
}

#[derive(Debug, Serialize)]
pub struct ImpactedFunctionDto {
    pub symbol: SymbolIdDto,
    pub start_line: u32,
    pub end_line: u32,
    pub hop_distance: usize,
    pub path_to_changed: Vec<CallStepDto>,
}

impl From<&ImpactedFunction> for ImpactedFunctionDto {
    fn from(imp: &ImpactedFunction) -> Self {
        ImpactedFunctionDto {
            symbol: SymbolIdDto::from(&imp.id),
            start_line: imp.start_line,
            end_line: imp.end_line,
            hop_distance: imp.path_to_changed.len(),
            path_to_changed: imp.path_to_changed.iter().map(CallStepDto::from).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UnresolvedCallDto {
    pub caller: SymbolIdDto,
    pub callee_name: String,
    pub path_prefix: Vec<String>,
    pub call_kind: &'static str,
    pub call_site: CallSiteDto,
    pub reason: String,
    pub candidates: Vec<SymbolIdDto>,
}

#[derive(Debug, Serialize)]
pub struct SkippedChangeDto {
    pub file: String,
    pub fn_name: String,
    pub side: &'static str,
    pub reason: String,
    pub candidates: Vec<SymbolIdDto>,
}

impl From<&SkippedChanged> for SkippedChangeDto {
    fn from(s: &SkippedChanged) -> Self {
        SkippedChangeDto {
            file: s.file.clone(),
            fn_name: s.fn_name.clone(),
            side: match s.side {
                DiffSide::Old => "Old",
                DiffSide::New => "New",
            },
            reason: format!("{:?}", s.reason),
            candidates: s.candidates.iter().map(SymbolIdDto::from).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ModuleDiagnosticDto {
    pub crate_root_file: String,
    pub declaring_file: String,
    pub declared_name: String,
    pub candidate_paths: [String; 2],
    pub status: String,
}

impl From<&ModuleDiagnostic> for ModuleDiagnosticDto {
    fn from(d: &ModuleDiagnostic) -> Self {
        let status = match &d.status {
            ModuleResolutionStatus::Resolved(p) => format!("Resolved({p})"),
            other => format!("{other:?}"),
        };
        ModuleDiagnosticDto {
            crate_root_file: d.crate_id.root_file.clone(),
            declaring_file: d.declaring_file.clone(),
            declared_name: d.declared_name.clone(),
            candidate_paths: d.candidate_paths.clone(),
            status,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RiskAssessmentDto {
    pub disclaimer: &'static str,
    pub score: Option<u8>,
    pub level: &'static str,
    pub data_completeness_pct: u8,
    pub factors: Vec<RiskFactorDto>,
    pub summary_facts: RiskSummaryFactsDto,
    pub caveats: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct RiskFactorDto {
    pub kind: String,
    pub nature: &'static str,
    pub status: &'static str,
    pub base_weight: u8,
    pub normalized_score: Option<u8>,
    pub weighted_contribution: Option<u8>,
    pub explanation: String,
    pub evidence: Vec<RiskEvidenceDto>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type")]
pub enum RiskEvidenceDto {
    FanOut {
        unique_impacted_count: usize,
        direct_impacted_count: usize,
        indirect_impacted_count: usize,
    },
    Depth {
        max_impact_depth: usize,
        witness_caller: Option<SymbolIdDto>,
        witness_path: Vec<CallStepDto>,
    },
    FileChurn {
        file: String,
        distinct_commit_count: usize,
        window_days: u32,
        commits_inspected: usize,
        truncated: bool,
        churn_status: &'static str,
    },
    TestProtection {
        has_inline_tests: bool,
        associated_integration_test_files: Vec<String>,
        repo_has_tests: bool,
        disclaimer: &'static str,
    },
    Unavailable {
        reason: String,
    },
}

#[derive(Debug, Serialize)]
pub struct RiskSummaryFactsDto {
    pub matched_changed_function_count: usize,
    pub changed_file_count: usize,
    pub unique_impacted_function_count: usize,
    pub max_impact_depth: usize,
    pub unresolved_call_count: usize,
    pub skipped_change_count: usize,
}

fn map_risk_assessment(a: &RiskAssessment, collection_caveats: &[String]) -> RiskAssessmentDto {
    let mut caveats: Vec<String> = collection_caveats.to_vec();
    caveats.extend(a.caveats.iter().cloned());

    RiskAssessmentDto {
        disclaimer: "Risk score is a review-priority heuristic, not a probability that the code contains a bug.",
        score: a.score,
        level: match a.level {
            RiskLevel::Unknown => "Unknown",
            RiskLevel::Low => "Low",
            RiskLevel::Moderate => "Moderate",
            RiskLevel::High => "High",
            RiskLevel::Critical => "Critical",
        },
        data_completeness_pct: a.data_completeness_pct,
        factors: a.factors.iter().map(map_risk_factor).collect(),
        summary_facts: RiskSummaryFactsDto {
            matched_changed_function_count: a.summary_facts.matched_changed_function_count,
            changed_file_count: a.summary_facts.changed_file_count,
            unique_impacted_function_count: a.summary_facts.unique_impacted_function_count,
            max_impact_depth: a.summary_facts.max_impact_depth,
            unresolved_call_count: a.summary_facts.unresolved_call_count,
            skipped_change_count: a.summary_facts.skipped_change_count,
        },
        caveats,
    }
}

fn map_risk_factor(f: &RiskFactor) -> RiskFactorDto {
    RiskFactorDto {
        kind: format!("{:?}", f.kind),
        nature: match f.nature {
            SignalNature::MeasuredFact => "MeasuredFact",
            SignalNature::Heuristic => "Heuristic",
        },
        status: match f.status {
            EvidenceStatus::Available => "Available",
            EvidenceStatus::Partial => "Partial",
            EvidenceStatus::Unavailable => "Unavailable",
        },
        base_weight: f.base_weight,
        normalized_score: f.normalized_score,
        weighted_contribution: f.weighted_contribution,
        explanation: f.explanation.clone(),
        evidence: f.evidence.iter().map(map_risk_evidence).collect(),
    }
}

fn map_risk_evidence(ev: &RiskEvidence) -> RiskEvidenceDto {
    match ev {
        RiskEvidence::FanOut {
            unique_impacted_count,
            direct_impacted_count,
            indirect_impacted_count,
        } => RiskEvidenceDto::FanOut {
            unique_impacted_count: *unique_impacted_count,
            direct_impacted_count: *direct_impacted_count,
            indirect_impacted_count: *indirect_impacted_count,
        },
        RiskEvidence::Depth {
            max_impact_depth,
            witness_caller,
            witness_path,
        } => RiskEvidenceDto::Depth {
            max_impact_depth: *max_impact_depth,
            witness_caller: witness_caller.as_ref().map(SymbolIdDto::from),
            witness_path: witness_path.iter().map(CallStepDto::from).collect(),
        },
        RiskEvidence::FileChurn {
            file,
            distinct_commit_count,
            window_days,
            commits_inspected,
            truncated,
            churn_status,
        } => RiskEvidenceDto::FileChurn {
            file: file.clone(),
            distinct_commit_count: *distinct_commit_count,
            window_days: *window_days,
            commits_inspected: *commits_inspected,
            truncated: *truncated,
            churn_status: match churn_status {
                ChurnStatus::Complete => "Complete",
                ChurnStatus::Partial => "Partial",
                ChurnStatus::InsufficientHistory => "InsufficientHistory",
            },
        },
        RiskEvidence::TestProtection {
            has_inline_tests,
            associated_integration_test_files,
            repo_has_tests,
        } => RiskEvidenceDto::TestProtection {
            has_inline_tests: *has_inline_tests,
            associated_integration_test_files: associated_integration_test_files.clone(),
            repo_has_tests: *repo_has_tests,
            disclaimer: "Static test presence does not establish execution or coverage.",
        },
        RiskEvidence::Unavailable { reason } => RiskEvidenceDto::Unavailable {
            reason: reason.clone(),
        },
    }
}

fn map_report_to_response(report: &AnalysisReport) -> AnalyzeApiResponse {
    let changed_files: Vec<ChangedFileDto> = report
        .files
        .iter()
        .map(|f| {
            let fd = &f.file_diff;
            let status = match fd.status {
                DiffStatus::Added => "Added",
                DiffStatus::Modified => "Modified",
                DiffStatus::Deleted => "Deleted",
                DiffStatus::Renamed => "Renamed",
            };
            ChangedFileDto {
                old_path: fd.old_path.clone(),
                new_path: fd.new_path.clone(),
                status,
                old_ranges: fd.old_ranges.iter().map(LineRangeDto::from).collect(),
                new_ranges: fd.new_ranges.iter().map(LineRangeDto::from).collect(),
                warnings: f.warnings.clone(),
            }
        })
        .collect();

    let mut changed_functions: Vec<ChangedFunctionDto> = Vec::new();
    for f in &report.files {
        let file = if f.file_diff.new_path.is_empty() {
            &f.file_diff.old_path
        } else {
            &f.file_diff.new_path
        };
        for cf in &f.classified_functions {
            changed_functions.push(ChangedFunctionDto {
                file: file.clone(),
                name: cf.name.clone(),
                change_kind: match cf.kind {
                    FunctionChangeKind::Added => "Added",
                    FunctionChangeKind::Modified => "Modified",
                    FunctionChangeKind::Deleted => "Deleted",
                },
            });
        }
    }

    let mut snapshot_ref = None;
    let mut graph_stats = None;
    let mut matched_changed_functions = Vec::new();
    let mut directly_impacted = Vec::new();
    let mut indirectly_impacted = Vec::new();
    let mut unresolved_calls = Vec::new();
    let mut skipped_changes = Vec::new();
    let mut module_diagnostics = Vec::new();
    let mut caveats = vec![
        "Potential impact indicates static caller reachability, not a confirmed runtime bug."
            .to_string(),
    ];

    if let Some(p2) = &report.phase2 {
        snapshot_ref = Some(p2.snapshot_ref.clone());
        graph_stats = Some(GraphStatsDto {
            crate_root_count: p2.crate_root_count,
            node_count: p2.node_count,
            edge_count: p2.edge_count,
            unresolved_call_count: p2.impact_result.unresolved_calls.len(),
            skipped_change_count: p2.all_skipped.len(),
        });

        for (cref, m) in &p2.match_entries {
            let ownership = match p2.ownership_map.get(&cref.file) {
                Some(FileOwnership::OwnedBy(co))
                    if co.crate_id.confidence == CrateConfidence::Heuristic =>
                {
                    "HeuristicCrate"
                }
                Some(FileOwnership::OwnedBy(_)) => "Owned",
                Some(FileOwnership::SharedBy(_)) => "Shared",
                Some(FileOwnership::Unowned) | None => "Unowned",
            };
            let (match_status, matched_symbol, candidates) = match m {
                MatchResult::Confirmed(id) => {
                    ("Confirmed", Some(SymbolIdDto::from(id)), Vec::new())
                }
                MatchResult::Probable(id) => ("Probable", Some(SymbolIdDto::from(id)), Vec::new()),
                MatchResult::Ambiguous(cands) => (
                    "Ambiguous",
                    None,
                    cands.iter().map(SymbolIdDto::from).collect(),
                ),
                MatchResult::NotFound => ("NotFound", None, Vec::new()),
            };
            matched_changed_functions.push(MatchedChangedFunctionDto {
                file: cref.file.clone(),
                fn_name: cref.fn_name.clone(),
                start_line: cref.start_line,
                end_line: cref.end_line,
                ownership,
                match_status,
                matched_symbol,
                candidates,
            });
        }

        for imp in &p2.impact_result.impacted {
            if imp.path_to_changed.len() == 1 {
                directly_impacted.push(ImpactedFunctionDto::from(imp));
            } else if imp.path_to_changed.len() >= 2 {
                indirectly_impacted.push(ImpactedFunctionDto::from(imp));
            }
        }

        unresolved_calls = p2
            .impact_result
            .unresolved_calls
            .iter()
            .map(|u| UnresolvedCallDto {
                caller: SymbolIdDto::from(&u.caller_id),
                callee_name: u.callee_name.clone(),
                path_prefix: u.path_prefix.clone(),
                call_kind: match u.call_kind {
                    CallKind::Free => "Free",
                    CallKind::Method => "Method",
                    CallKind::Complex => "Complex",
                },
                call_site: CallSiteDto {
                    file: u.call_site_file.clone(),
                    start_line: u.call_site_start_line,
                    start_col: u.call_site_start_col,
                    end_line: u.call_site_end_line,
                    end_col: u.call_site_end_col,
                },
                reason: format!("{:?}", u.reason),
                candidates: u.candidates.iter().map(SymbolIdDto::from).collect(),
            })
            .collect();

        skipped_changes = p2.all_skipped.iter().map(SkippedChangeDto::from).collect();
        module_diagnostics = p2
            .module_diagnostics
            .iter()
            .map(ModuleDiagnosticDto::from)
            .collect();
    }

    let risk_assessment = report.phase3.as_ref().map(|p3| {
        caveats.extend(p3.collection_caveats.iter().cloned());
        caveats.extend(p3.assessment.caveats.iter().cloned());
        map_risk_assessment(&p3.assessment, &p3.collection_caveats)
    });

    AnalyzeApiResponse {
        metadata: MetadataDto {
            version: env!("CARGO_PKG_VERSION"),
            repo_path: report.repo_path.to_string_lossy().into_owned(),
            base_ref: report.base_ref.clone(),
            target_ref: report.target_ref.clone(),
            snapshot_ref,
            any_changed_files: report.any_changed_files,
            total_changed_functions: report.total_changed_functions,
            files_with_function_hits: report.files_with_function_hits,
        },
        changed_files,
        changed_functions,
        graph_stats,
        matched_changed_functions,
        directly_impacted,
        indirectly_impacted,
        unresolved_calls,
        skipped_changes,
        module_diagnostics,
        risk_assessment,
        caveats,
    }
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

async fn health_handler() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn analyze_handler(
    State(state): State<AppState>,
    payload: Result<Json<AnalyzeApiRequest>, JsonRejection>,
) -> Response {
    let Json(body) = match payload {
        Ok(p) => p,
        Err(rejection) => {
            let status = rejection.status();
            let code = match status {
                StatusCode::PAYLOAD_TOO_LARGE => "PAYLOAD_TOO_LARGE",
                StatusCode::UNSUPPORTED_MEDIA_TYPE => "UNSUPPORTED_MEDIA_TYPE",
                _ => "INVALID_JSON",
            };
            return error_response(status, code, rejection.body_text());
        }
    };

    let req = AnalyzeRequest {
        repo_path: PathBuf::from(body.repo_path.trim()),
        base_ref: body.base_ref.trim().to_string(),
        target_ref: body.target_ref.trim().to_string(),
        include_graph: body.include_graph,
        include_risk: body.include_risk,
    };

    // Validate before consuming a concurrency slot.
    if let Err(err) = pipeline::validate_request(&req) {
        return map_analysis_error(err);
    }

    let permit = match state.concurrency_limit.clone().acquire_owned().await {
        Ok(p) => p,
        Err(_) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVER_SHUTTING_DOWN",
                "Server is unable to accept analysis requests.",
            );
        }
    };

    // Move the permit into the blocking closure so it remains held until
    // synchronous analysis finishes, even if the handler future is cancelled.
    let join_res = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        pipeline::analyze(&req)
    })
    .await;
    match join_res {
        Ok(Ok(report)) => (StatusCode::OK, Json(map_report_to_response(&report))).into_response(),
        Ok(Err(err)) => map_analysis_error(err),
        Err(_) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_ERROR",
            "Analysis task terminated unexpectedly.",
        ),
    }
}
