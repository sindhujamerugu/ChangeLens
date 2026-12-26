//! Axum REST API layer exposing the shared ChangeLens [`pipeline`].
//!
//! Endpoints:
//! - `GET /health` — server health and application version.
//! - `POST /api/analyze` — commit-based change, impact, and risk analysis.

use crate::automation::{AutomationConfig, AutomationState, JobStatus, ParsedWebhookEvent};
use crate::git::{
    self, BranchInfo, ChurnStatus, CommitInfo, DiffStatus, LineRange, RepoDiscovery,
    SuggestedComparison,
};
use crate::github::{self, GitHubError, GitHubState, GitHubStatusDto};
use crate::graph::{FileOwnership, ModuleDiagnostic, ResolutionMethod};
use crate::impact::{CallStep, DiffSide, ImpactedFunction, MatchResult, SkippedChanged};
use crate::parser::{CallKind, CrateConfidence, ImplContext, ModuleResolutionStatus, SymbolId};
use crate::pipeline::{
    self, AnalysisCoverage, AnalysisDiagnostic, AnalysisError, AnalysisReport, AnalysisStatus,
    AnalyzeRequest, FunctionChangeKind, LanguageFileCount, UnsupportedChangedFile,
};
use crate::scorer::{
    EvidenceStatus, RiskAssessment, RiskEvidence, RiskFactor, RiskIntelligenceReport, RiskLevel,
    SignalNature,
};
use axum::body::Bytes;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Maximum accepted JSON request body size (64 KiB).
pub const MAX_REQUEST_BODY_BYTES: usize = 64 * 1024;

/// Maximum accepted GitHub webhook payload size (256 KiB).
pub const MAX_WEBHOOK_BODY_BYTES: usize = 256 * 1024;

/// Default maximum number of concurrent analysis tasks.
pub const DEFAULT_MAX_CONCURRENCY: usize = 4;

/// Shared server state. Holds only immutable configuration and a concurrency limiter.
#[derive(Clone)]
pub struct AppState {
    concurrency_limit: Arc<Semaphore>,
    pub github: GitHubState,
    pub automation: AutomationState,
}

impl AppState {
    pub fn new(max_concurrency: usize) -> Self {
        Self::with_github(max_concurrency, GitHubState::default())
    }

    pub fn with_github(max_concurrency: usize, github: GitHubState) -> Self {
        let limit = max_concurrency.max(1);
        let automation = AutomationState::new(AutomationConfig::from_env(limit));
        AppState {
            concurrency_limit: Arc::new(Semaphore::new(limit)),
            github,
            automation,
        }
    }

    pub fn with_automation(
        max_concurrency: usize,
        github: GitHubState,
        automation: AutomationState,
    ) -> Self {
        let limit = max_concurrency.max(1);
        AppState {
            concurrency_limit: Arc::new(Semaphore::new(limit)),
            github,
            automation,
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
    let webhook_route = Router::new()
        .route("/api/github/webhook", post(github_webhook_handler))
        .layer(DefaultBodyLimit::max(MAX_WEBHOOK_BODY_BYTES));

    let api_routes = Router::new()
        .route("/health", get(health_handler))
        .route("/api/github/status", get(github_status_handler))
        .route("/api/github/auth/start", get(github_auth_start_handler))
        .route("/api/github/callback", get(github_callback_handler))
        .route("/api/github/logout", post(github_logout_handler))
        .route("/api/github/repos", get(github_repos_handler))
        .route("/api/github/repo/discover", post(github_discover_handler))
        .route("/api/github/analyze", post(github_analyze_handler))
        .route("/api/automation/status", get(automation_status_handler))
        .route(
            "/api/automation/repos",
            get(automation_list_repos_handler).post(automation_connect_repo_handler),
        )
        .route(
            "/api/automation/repos/{owner}/{repo}",
            patch(automation_update_repo_handler).delete(automation_disconnect_repo_handler),
        )
        .route(
            "/api/automation/repos/{owner}/{repo}/analyze",
            post(automation_manual_analyze_handler),
        )
        .route("/api/automation/jobs", get(automation_list_jobs_handler))
        .route("/api/automation/jobs/{id}", get(automation_get_job_handler))
        .route(
            "/api/automation/jobs/{id}/cancel",
            post(automation_cancel_job_handler),
        )
        .route(
            "/api/automation/jobs/{id}/retry",
            post(automation_retry_job_handler),
        )
        .route("/api/repo/discover", post(discover_repo_handler))
        .route("/api/analyze", post(analyze_handler))
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES));

    api_routes.merge(webhook_route).with_state(state)
}

#[derive(Debug, Deserialize)]
pub struct GitHubReposQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_per_page")]
    pub per_page: u32,
}

fn default_page() -> u32 {
    1
}

fn default_per_page() -> u32 {
    30
}

#[derive(Debug, Deserialize)]
pub struct GitHubCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GitHubDiscoverApiRequest {
    pub repo_url: Option<String>,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GitHubAnalyzeApiRequest {
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub base_sha: String,
    pub target_sha: String,
    #[serde(default = "default_true")]
    pub include_graph: bool,
    #[serde(default = "default_true")]
    pub include_risk: bool,
}

fn map_github_error(err: GitHubError) -> Response {
    match err {
        GitHubError::OAuthNotConfigured(msg) => error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "GITHUB_OAUTH_NOT_CONFIGURED",
            msg,
        ),
        GitHubError::InvalidInput(msg) => {
            error_response(StatusCode::BAD_REQUEST, "INVALID_GITHUB_REQUEST", msg)
        }
        GitHubError::Unauthorized(msg) => {
            error_response(StatusCode::UNAUTHORIZED, "GITHUB_UNAUTHORIZED", msg)
        }
        GitHubError::Forbidden(msg) => {
            error_response(StatusCode::FORBIDDEN, "GITHUB_FORBIDDEN", msg)
        }
        GitHubError::NotFound(msg) => {
            error_response(StatusCode::NOT_FOUND, "GITHUB_NOT_FOUND", msg)
        }
        GitHubError::EmptyRepository(msg) => {
            error_response(StatusCode::CONFLICT, "GITHUB_EMPTY_REPO", msg)
        }
        GitHubError::RateLimited(msg) => {
            error_response(StatusCode::TOO_MANY_REQUESTS, "GITHUB_RATE_LIMITED", msg)
        }
        GitHubError::Upstream(msg) => {
            error_response(StatusCode::BAD_GATEWAY, "GITHUB_UPSTREAM_ERROR", msg)
        }
    }
}

fn resolve_owner_repo(req: &GitHubDiscoverApiRequest) -> Result<(String, String), GitHubError> {
    if let Some(ref url) = req.repo_url
        && !url.trim().is_empty()
    {
        return github::parse_github_url(url);
    }
    match (req.owner.as_deref(), req.repo.as_deref()) {
        (Some(owner), Some(repo)) => {
            github::validate_repo_segment(owner.trim(), "owner")?;
            github::validate_repo_segment(repo.trim(), "repo")?;
            Ok((owner.trim().to_string(), repo.trim().to_string()))
        }
        _ => Err(GitHubError::InvalidInput(
            "Provide a valid https://github.com/<owner>/<repo> URL or owner + repo.".to_string(),
        )),
    }
}

// ---------------------------------------------------------------------------
// Request & error DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RepoDiscoverApiRequest {
    pub repo_path: String,
    #[serde(default = "default_commit_limit")]
    pub max_commits: usize,
}

fn default_commit_limit() -> usize {
    git::DEFAULT_DISCOVERY_COMMIT_LIMIT
}

#[derive(Debug, Serialize)]
pub struct CommitInfoDto {
    pub hash: String,
    pub short_hash: String,
    pub summary: String,
    pub author: String,
    pub timestamp: i64,
    pub parent_hashes: Vec<String>,
    pub is_merge: bool,
    pub is_initial: bool,
}

impl From<&CommitInfo> for CommitInfoDto {
    fn from(c: &CommitInfo) -> Self {
        CommitInfoDto {
            hash: c.hash.clone(),
            short_hash: c.short_hash.clone(),
            summary: c.summary.clone(),
            author: c.author.clone(),
            timestamp: c.timestamp,
            parent_hashes: c.parent_hashes.clone(),
            is_merge: c.is_merge,
            is_initial: c.is_initial,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct BranchInfoDto {
    pub name: String,
    pub is_head: bool,
    pub head_hash: String,
    pub head_short_hash: String,
    pub head_summary: String,
    pub parent_hash: Option<String>,
    pub parent_short_hash: Option<String>,
    pub parent_summary: Option<String>,
}

impl From<&BranchInfo> for BranchInfoDto {
    fn from(b: &BranchInfo) -> Self {
        BranchInfoDto {
            name: b.name.clone(),
            is_head: b.is_head,
            head_hash: b.head_hash.clone(),
            head_short_hash: b.head_short_hash.clone(),
            head_summary: b.head_summary.clone(),
            parent_hash: b.parent_hash.clone(),
            parent_short_hash: b.parent_short_hash.clone(),
            parent_summary: b.parent_summary.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SuggestedComparisonDto {
    pub base_hash: String,
    pub base_short_hash: String,
    pub base_summary: String,
    pub target_hash: String,
    pub target_short_hash: String,
    pub target_summary: String,
    pub label: String,
    pub is_merge_commit: bool,
}

impl From<&SuggestedComparison> for SuggestedComparisonDto {
    fn from(s: &SuggestedComparison) -> Self {
        SuggestedComparisonDto {
            base_hash: s.base_hash.clone(),
            base_short_hash: s.base_short_hash.clone(),
            base_summary: s.base_summary.clone(),
            target_hash: s.target_hash.clone(),
            target_short_hash: s.target_short_hash.clone(),
            target_summary: s.target_summary.clone(),
            label: s.label.clone(),
            is_merge_commit: s.is_merge_commit,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RepoDiscoveryDto {
    pub repo_name: String,
    pub repo_path: String,
    pub is_empty: bool,
    pub current_branch: Option<String>,
    pub detached_head: bool,
    pub head_commit: Option<CommitInfoDto>,
    pub branches: Vec<BranchInfoDto>,
    pub recent_commits: Vec<CommitInfoDto>,
    pub working_tree_dirty: bool,
    pub working_tree_changed_count: usize,
    pub suggested_comparison: Option<SuggestedComparisonDto>,
    pub warnings: Vec<String>,
}

impl From<&RepoDiscovery> for RepoDiscoveryDto {
    fn from(d: &RepoDiscovery) -> Self {
        RepoDiscoveryDto {
            repo_name: d.repo_name.clone(),
            repo_path: d.repo_path.clone(),
            is_empty: d.is_empty,
            current_branch: d.current_branch.clone(),
            detached_head: d.detached_head,
            head_commit: d.head_commit.as_ref().map(CommitInfoDto::from),
            branches: d.branches.iter().map(BranchInfoDto::from).collect(),
            recent_commits: d.recent_commits.iter().map(CommitInfoDto::from).collect(),
            working_tree_dirty: d.working_tree_dirty,
            working_tree_changed_count: d.working_tree_changed_count,
            suggested_comparison: d
                .suggested_comparison
                .as_ref()
                .map(SuggestedComparisonDto::from),
            warnings: d.warnings.clone(),
        }
    }
}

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
    pub analysis_coverage: AnalysisCoverageDto,
    pub changed_files: Vec<ChangedFileDto>,
    pub changed_functions: Vec<ChangedFunctionDto>,
    pub graph_stats: Option<GraphStatsDto>,
    pub matched_changed_functions: Vec<MatchedChangedFunctionDto>,
    pub directly_impacted: Vec<ImpactedFunctionDto>,
    pub indirectly_impacted: Vec<ImpactedFunctionDto>,
    pub resolved_edges: Vec<ResolvedEdgeDto>,
    pub unresolved_calls: Vec<UnresolvedCallDto>,
    pub skipped_changes: Vec<SkippedChangeDto>,
    pub module_diagnostics: Vec<ModuleDiagnosticDto>,
    pub risk_assessment: Option<RiskAssessmentDto>,
    pub caveats: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct UnsupportedChangedFileDto {
    pub old_path: String,
    pub new_path: String,
    pub status: &'static str,
    pub extension: String,
    pub detected_language: String,
    pub reason: String,
}

impl From<&UnsupportedChangedFile> for UnsupportedChangedFileDto {
    fn from(u: &UnsupportedChangedFile) -> Self {
        let status = match u.status {
            DiffStatus::Added => "Added",
            DiffStatus::Modified => "Modified",
            DiffStatus::Deleted => "Deleted",
            DiffStatus::Renamed => "Renamed",
        };
        UnsupportedChangedFileDto {
            old_path: u.old_path.clone(),
            new_path: u.new_path.clone(),
            status,
            extension: u.extension.clone(),
            detected_language: u.detected_language.clone(),
            reason: u.reason.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LanguageFileCountDto {
    pub language: String,
    pub changed_count: usize,
    pub analyzed_count: usize,
    pub unsupported_count: usize,
}

impl From<&LanguageFileCount> for LanguageFileCountDto {
    fn from(l: &LanguageFileCount) -> Self {
        LanguageFileCountDto {
            language: l.language.clone(),
            changed_count: l.changed_count,
            analyzed_count: l.analyzed_count,
            unsupported_count: l.unsupported_count,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AnalysisDiagnosticDto {
    pub file: String,
    pub stage: String,
    pub category: String,
    pub message: String,
}

impl From<&AnalysisDiagnostic> for AnalysisDiagnosticDto {
    fn from(d: &AnalysisDiagnostic) -> Self {
        AnalysisDiagnosticDto {
            file: d.file.clone(),
            stage: d.stage.clone(),
            category: d.category.clone(),
            message: d.message.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AnalysisCoverageDto {
    pub analysis_status: &'static str,
    pub supported_languages: Vec<String>,
    pub total_changed_files: usize,
    pub analyzed_file_count: usize,
    pub unsupported_file_count: usize,
    pub language_counts: Vec<LanguageFileCountDto>,
    pub unsupported_files: Vec<UnsupportedChangedFileDto>,
    pub diagnostics: Vec<AnalysisDiagnosticDto>,
}

impl From<&AnalysisCoverage> for AnalysisCoverageDto {
    fn from(c: &AnalysisCoverage) -> Self {
        let analysis_status = match c.analysis_status {
            AnalysisStatus::NoChanges => "NoChanges",
            AnalysisStatus::NoSupportedFiles => "NoSupportedFiles",
            AnalysisStatus::Partial => "Partial",
            AnalysisStatus::Complete => "Complete",
        };
        AnalysisCoverageDto {
            analysis_status,
            supported_languages: c.supported_languages.clone(),
            total_changed_files: c.total_changed_files,
            analyzed_file_count: c.analyzed_file_count,
            unsupported_file_count: c.unsupported_file_count,
            language_counts: c
                .language_counts
                .iter()
                .map(LanguageFileCountDto::from)
                .collect(),
            unsupported_files: c
                .unsupported_files
                .iter()
                .map(UnsupportedChangedFileDto::from)
                .collect(),
            diagnostics: c
                .diagnostics
                .iter()
                .map(AnalysisDiagnosticDto::from)
                .collect(),
        }
    }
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
pub struct ResolutionMetricsDto {
    pub total_call_sites: usize,
    pub resolved_call_sites: usize,
    pub ambiguous_call_sites: usize,
    pub unsupported_call_sites: usize,
    pub unresolved_call_sites: usize,
    pub external_call_sites: usize,
    pub internal_unresolved_call_sites: usize,
    pub resolution_ratio_pct: Option<u8>,
}

#[derive(Debug, Serialize)]
pub struct GraphStatsDto {
    pub crate_root_count: usize,
    pub node_count: usize,
    pub edge_count: usize,
    pub unresolved_call_count: usize,
    pub skipped_change_count: usize,
    pub resolution_metrics: ResolutionMetricsDto,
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
pub struct ResolvedEdgeDto {
    pub caller: SymbolIdDto,
    pub callee: SymbolIdDto,
    pub call_site: CallSiteDto,
    pub resolution_method: &'static str,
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
pub struct AnalysisConfidenceDto {
    pub score_pct: u8,
    pub band: &'static str,
    pub language_coverage_pct: u8,
    pub factor_availability_pct: u8,
    pub resolution_ratio_pct: Option<u8>,
    pub match_completeness_pct: Option<u8>,
    pub reasons: Vec<String>,
    pub disclaimer: &'static str,
}

#[derive(Debug, Serialize)]
pub struct RiskDimensionScoreDto {
    pub kind: &'static str,
    pub status: &'static str,
    pub base_weight: u8,
    pub normalized_score: Option<u8>,
    pub weighted_contribution: Option<u8>,
    pub explanation: String,
}

#[derive(Debug, Serialize)]
pub struct RiskDriverDto {
    pub dimension: &'static str,
    pub direction: &'static str,
    pub contribution_pts: Option<u8>,
    pub explanation: String,
}

#[derive(Debug, Serialize)]
pub struct HistoricalValidationDto {
    pub feasible: bool,
    pub commits_inspected: usize,
    pub fix_keyword_commits: usize,
    pub revert_commits: usize,
    pub truncated: bool,
    pub summary: String,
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
    pub risk_category: Option<&'static str>,
    pub intelligence_score: Option<u8>,
    pub guardrail_applied: Option<String>,
    pub confidence: Option<AnalysisConfidenceDto>,
    pub dimensions: Vec<RiskDimensionScoreDto>,
    pub drivers: Vec<RiskDriverDto>,
    pub summary_explanation: Option<String>,
    pub limitations: Vec<String>,
    pub historical_validation: Option<HistoricalValidationDto>,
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

fn map_risk_assessment(
    a: &RiskAssessment,
    intelligence: Option<&RiskIntelligenceReport>,
    collection_caveats: &[String],
) -> RiskAssessmentDto {
    let mut caveats: Vec<String> = collection_caveats.to_vec();
    caveats.extend(a.caveats.iter().cloned());

    let (
        risk_category,
        intelligence_score,
        guardrail_applied,
        confidence,
        dimensions,
        drivers,
        summary_explanation,
        limitations,
        historical_validation,
    ) = match intelligence {
        Some(intel) => (
            Some(intel.category.as_str()),
            intel.score,
            intel.guardrail_applied.clone(),
            Some(AnalysisConfidenceDto {
                score_pct: intel.confidence.score_pct,
                band: intel.confidence.band.as_str(),
                language_coverage_pct: intel.confidence.language_coverage_pct,
                factor_availability_pct: intel.confidence.factor_availability_pct,
                resolution_ratio_pct: intel.confidence.resolution_ratio_pct,
                match_completeness_pct: intel.confidence.match_completeness_pct,
                reasons: intel.confidence.reasons.clone(),
                disclaimer: intel.confidence.disclaimer,
            }),
            intel
                .dimensions
                .iter()
                .map(|d| RiskDimensionScoreDto {
                    kind: d.kind.as_str(),
                    status: match d.status {
                        EvidenceStatus::Available => "Available",
                        EvidenceStatus::Partial => "Partial",
                        EvidenceStatus::Unavailable => "Unavailable",
                    },
                    base_weight: d.base_weight,
                    normalized_score: d.normalized_score,
                    weighted_contribution: d.weighted_contribution,
                    explanation: d.explanation.clone(),
                })
                .collect(),
            intel
                .drivers
                .iter()
                .map(|dr| RiskDriverDto {
                    dimension: dr.dimension,
                    direction: dr.direction,
                    contribution_pts: dr.contribution_pts,
                    explanation: dr.explanation.clone(),
                })
                .collect(),
            Some(intel.summary_explanation.clone()),
            intel.limitations.clone(),
            Some(HistoricalValidationDto {
                feasible: intel.historical_validation.feasible,
                commits_inspected: intel.historical_validation.commits_inspected,
                fix_keyword_commits: intel.historical_validation.fix_keyword_commits,
                revert_commits: intel.historical_validation.revert_commits,
                truncated: intel.historical_validation.truncated,
                summary: intel.historical_validation.summary.clone(),
            }),
        ),
        None => (
            None,
            None,
            None,
            None,
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            None,
        ),
    };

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
        risk_category,
        intelligence_score,
        guardrail_applied,
        confidence,
        dimensions,
        drivers,
        summary_explanation,
        limitations,
        historical_validation,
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
    let mut resolved_edges = Vec::new();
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
            resolution_metrics: ResolutionMetricsDto {
                total_call_sites: p2.resolution_metrics.total_call_sites,
                resolved_call_sites: p2.resolution_metrics.resolved_call_sites,
                ambiguous_call_sites: p2.resolution_metrics.ambiguous_call_sites,
                unsupported_call_sites: p2.resolution_metrics.unsupported_call_sites,
                unresolved_call_sites: p2.resolution_metrics.unresolved_call_sites,
                external_call_sites: p2.resolution_metrics.external_call_sites,
                internal_unresolved_call_sites: p2
                    .resolution_metrics
                    .internal_unresolved_call_sites,
                resolution_ratio_pct: p2.resolution_metrics.resolution_ratio_pct,
            },
        });

        for (cref, m) in &p2.match_entries {
            let ownership = if git::is_js_ts_source_path(&cref.file) {
                "JsTsModule"
            } else {
                match p2.ownership_map.get(&cref.file) {
                    Some(FileOwnership::OwnedBy(co))
                        if co.crate_id.confidence == CrateConfidence::Heuristic =>
                    {
                        "HeuristicCrate"
                    }
                    Some(FileOwnership::OwnedBy(_)) => "Owned",
                    Some(FileOwnership::SharedBy(_)) => "Shared",
                    Some(FileOwnership::Unowned) | None => "Unowned",
                }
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

        for edge in &p2.resolved_edges {
            resolved_edges.push(ResolvedEdgeDto {
                caller: SymbolIdDto::from(&edge.caller_id),
                callee: SymbolIdDto::from(&edge.callee_id),
                call_site: CallSiteDto {
                    file: edge.call_site_file.clone(),
                    start_line: edge.call_site_start_line,
                    start_col: edge.call_site_start_col,
                    end_line: edge.call_site_end_line,
                    end_col: edge.call_site_end_col,
                },
                resolution_method: match edge.resolution_method {
                    ResolutionMethod::UnambiguousFreeCall => "UnambiguousFreeCall",
                    ResolutionMethod::SelfMethodOnInherentImpl => "SelfMethodOnInherentImpl",
                },
            });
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
        map_risk_assessment(
            &p3.assessment,
            p3.intelligence.as_ref(),
            &p3.collection_caveats,
        )
    });

    let analysis_coverage = AnalysisCoverageDto::from(&report.coverage);
    if report.coverage.analysis_status == AnalysisStatus::NoSupportedFiles {
        caveats.push(format!(
            "No supported source files were analyzed: all {} changed file(s) use unsupported languages/file types.",
            report.coverage.unsupported_file_count
        ));
    } else if report.coverage.analysis_status == AnalysisStatus::Partial {
        caveats.push(format!(
            "Partial analysis coverage: {} of {} changed file(s) were analyzed; {} unsupported file(s) were skipped.",
            report.coverage.analyzed_file_count,
            report.coverage.total_changed_files,
            report.coverage.unsupported_file_count
        ));
    }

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
        analysis_coverage,
        changed_files,
        changed_functions,
        graph_stats,
        matched_changed_functions,
        directly_impacted,
        indirectly_impacted,
        resolved_edges,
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

async fn github_status_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Json<GitHubStatusDto> {
    let session = state.github.get_session(&headers).await;
    Json(GitHubStatusDto {
        oauth_configured: state.github.config.oauth.is_some(),
        oauth_config_error: state.github.config.oauth_config_error.clone(),
        connected: session.is_some(),
        user: session.map(|(_, s)| s.user),
    })
}

async fn github_auth_start_handler(State(state): State<AppState>) -> Response {
    if state.github.config.oauth.is_none() {
        let msg = state
            .github
            .config
            .oauth_config_error
            .clone()
            .unwrap_or_else(|| {
                "GitHub OAuth is not configured. Set GITHUB_CLIENT_ID, GITHUB_CLIENT_SECRET, and GITHUB_OAUTH_REDIRECT_URI on the backend server."
                    .to_string()
            });
        return map_github_error(GitHubError::OAuthNotConfigured(msg));
    }
    let oauth_state = match state.github.create_oauth_state().await {
        Ok(s) => s,
        Err(err) => return map_github_error(err),
    };
    match state.github.build_authorize_url(&oauth_state) {
        Ok(url) => Redirect::temporary(&url).into_response(),
        Err(err) => map_github_error(err),
    }
}

async fn github_callback_handler(
    State(state): State<AppState>,
    Query(query): Query<GitHubCallbackQuery>,
) -> Response {
    let frontend_ws = format!("{}/workspace", state.github.config.frontend_url);
    if query.error.is_some() {
        return Redirect::temporary(&format!("{frontend_ws}?github_error=access_denied"))
            .into_response();
    }
    let (Some(code), Some(oauth_state)) = (query.code, query.state) else {
        return Redirect::temporary(&format!("{frontend_ws}?github_error=invalid_callback"))
            .into_response();
    };
    if !state.github.consume_oauth_state(&oauth_state).await {
        return Redirect::temporary(&format!("{frontend_ws}?github_error=invalid_state"))
            .into_response();
    }
    let token = match state.github.exchange_code_for_token(&code).await {
        Ok(t) => t,
        Err(_) => {
            return Redirect::temporary(&format!("{frontend_ws}?github_error=token_exchange"))
                .into_response();
        }
    };
    let user = match state.github.fetch_authenticated_user(&token).await {
        Ok(u) => u,
        Err(_) => {
            return Redirect::temporary(&format!("{frontend_ws}?github_error=user_fetch"))
                .into_response();
        }
    };
    let session_id = match state.github.create_session(token, user).await {
        Ok(id) => id,
        Err(_) => {
            return Redirect::temporary(&format!("{frontend_ws}?github_error=session_error"))
                .into_response();
        }
    };
    let secure = state
        .github
        .config
        .oauth
        .as_ref()
        .is_some_and(|o| o.secure_cookies);
    let cookie = github::build_session_cookie(&session_id, secure);
    let mut resp = Redirect::temporary(&format!("{frontend_ws}?github=connected")).into_response();
    if let Ok(val) = cookie.parse() {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

async fn github_logout_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    state.github.delete_session(&headers).await;
    let secure = state
        .github
        .config
        .oauth
        .as_ref()
        .is_some_and(|o| o.secure_cookies);
    let cookie = github::clear_session_cookie(secure);
    let mut resp = (
        StatusCode::OK,
        Json(serde_json::json!({ "connected": false })),
    )
        .into_response();
    if let Ok(val) = cookie.parse() {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

async fn github_repos_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<GitHubReposQuery>,
) -> Response {
    let Some((_, session)) = state.github.get_session(&headers).await else {
        return map_github_error(GitHubError::Unauthorized(
            "Connect your GitHub account first to browse your repositories.".to_string(),
        ));
    };
    match state
        .github
        .list_user_repos(&session, &query.q, query.page, query.per_page)
        .await
    {
        Ok(list) => (StatusCode::OK, Json(list)).into_response(),
        Err(err) => map_github_error(err),
    }
}

async fn github_discover_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<GitHubDiscoverApiRequest>, JsonRejection>,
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
    let (owner, repo) = match resolve_owner_repo(&body) {
        Ok(pair) => pair,
        Err(err) => return map_github_error(err),
    };
    let session = state.github.get_session(&headers).await.map(|(_, s)| s);
    match state
        .github
        .discover_repo(session.as_ref(), &owner, &repo, body.branch.as_deref())
        .await
    {
        Ok(discovery) => (StatusCode::OK, Json(discovery)).into_response(),
        Err(err) => map_github_error(err),
    }
}

async fn github_analyze_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<GitHubAnalyzeApiRequest>, JsonRejection>,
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

    let owner = body.owner.trim().to_string();
    let repo = body.repo.trim().to_string();
    let branch = body.branch.trim().to_string();
    let base_sha = body.base_sha.trim().to_string();
    let target_sha = body.target_sha.trim().to_string();

    if let Err(err) = github::validate_repo_segment(&owner, "owner")
        .and_then(|()| github::validate_repo_segment(&repo, "repo"))
        .and_then(|()| github::validate_branch_name(&branch))
        .and_then(|()| github::validate_commit_sha(&base_sha, "base_sha"))
        .and_then(|()| github::validate_commit_sha(&target_sha, "target_sha"))
    {
        return map_github_error(err);
    }

    let session = state.github.get_session(&headers).await.map(|(_, s)| s);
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

    let gh = state.github.clone();
    let owner_clone = owner.clone();
    let repo_clone = repo.clone();
    let include_graph = body.include_graph;
    let include_risk = body.include_risk;

    let join_res = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        match gh.fetch_bare_snapshot(
            &owner_clone,
            &repo_clone,
            &branch,
            &base_sha,
            &target_sha,
            session.as_ref(),
        ) {
            Ok(path) => {
                let req = AnalyzeRequest {
                    repo_path: path,
                    base_ref: base_sha,
                    target_ref: target_sha,
                    include_graph,
                    include_risk,
                };
                pipeline::analyze(&req).map_err(|e| (None, Some(e)))
            }
            Err(ghe) => Err((Some(ghe), None)),
        }
    })
    .await;

    match join_res {
        Ok(Ok(report)) => {
            let mut resp = map_report_to_response(&report);
            // Never expose the server's internal bare-cache filesystem path to clients.
            resp.metadata.repo_path = format!("https://github.com/{owner}/{repo}");
            (StatusCode::OK, Json(resp)).into_response()
        }
        Ok(Err((Some(ghe), _))) => map_github_error(ghe),
        Ok(Err((_, Some(ae)))) => map_analysis_error(ae),
        _ => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_ERROR",
            "GitHub analysis task terminated unexpectedly.",
        ),
    }
}

fn is_github_url_input(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("https://github.com/") || lower.starts_with("http://github.com/")
}

async fn discover_repo_handler(
    State(state): State<AppState>,
    payload: Result<Json<RepoDiscoverApiRequest>, JsonRejection>,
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

    let trimmed_path = body.repo_path.trim().to_string();
    if trimmed_path.is_empty() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "INVALID_REPO_PATH",
            "repo_path must not be empty",
        );
    }
    if is_github_url_input(&trimmed_path) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT",
            "GitHub repository URLs must use POST /api/github/repo/discover, not the legacy local /api/repo/discover endpoint.",
        );
    }
    if trimmed_path.chars().any(char::is_control) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "INVALID_REPO_PATH",
            "repo_path must not contain control characters",
        );
    }
    let path = PathBuf::from(&trimmed_path);
    if !path.exists() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "INVALID_REPO_PATH",
            format!("Repository path does not exist: {trimmed_path}"),
        );
    }
    if !path.is_dir() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "INVALID_REPO_PATH",
            format!("Repository path is not a directory: {trimmed_path}"),
        );
    }

    let max_commits = body.max_commits.clamp(1, git::MAX_DISCOVERY_COMMIT_LIMIT);
    let permit = match state.concurrency_limit.clone().acquire_owned().await {
        Ok(p) => p,
        Err(_) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVER_SHUTTING_DOWN",
                "Server is unable to accept discovery requests.",
            );
        }
    };

    let join_res = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        git::discover_repository(&path, max_commits)
    })
    .await;

    match join_res {
        Ok(Ok(info)) => (StatusCode::OK, Json(RepoDiscoveryDto::from(&info))).into_response(),
        Ok(Err(err)) => {
            let msg = format!("{err:#}");
            if msg.to_lowercase().contains("could not open git repository") {
                error_response(StatusCode::BAD_REQUEST, "INVALID_REPO_PATH", msg)
            } else {
                error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DISCOVERY_ERROR",
                    "Failed to inspect the Git repository.",
                )
            }
        }
        Err(_) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_ERROR",
            "Repository discovery task terminated unexpectedly.",
        ),
    }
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

    let raw_repo_path = body.repo_path.trim();
    if is_github_url_input(raw_repo_path) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT",
            "GitHub repository URLs must use POST /api/github/analyze, not the legacy local /api/analyze endpoint.",
        );
    }

    let req = AnalyzeRequest {
        repo_path: PathBuf::from(raw_repo_path),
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

// ---------------------------------------------------------------------------
// Phase 5 — GitHub Webhook & Automation Management Handlers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ConnectRepoRequest {
    pub repo_url: Option<String>,
    pub owner: Option<String>,
    pub repo: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub monitored_branches: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateRepoRequest {
    pub enabled: Option<bool>,
    pub monitored_branches: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct ListJobsQuery {
    pub repo: Option<String>,
    pub status: Option<String>,
}

fn parse_job_status(raw: &str) -> Option<JobStatus> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "pending" => Some(JobStatus::Pending),
        "running" => Some(JobStatus::Running),
        "completed" => Some(JobStatus::Completed),
        "failed" => Some(JobStatus::Failed),
        "cancelled" => Some(JobStatus::Cancelled),
        _ => None,
    }
}

fn map_json_rejection(rejection: JsonRejection) -> Response {
    let status = rejection.status();
    let code = match status {
        StatusCode::PAYLOAD_TOO_LARGE => "PAYLOAD_TOO_LARGE",
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "UNSUPPORTED_MEDIA_TYPE",
        _ => "INVALID_JSON",
    };
    error_response(status, code, rejection.body_text())
}

enum AutomationActor {
    Admin,
    Session(String),
    LocalSingleUser,
}

async fn authorize_automation(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<AutomationActor, Response> {
    if let Some(auth_val) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        && let Some(token) = auth_val.strip_prefix("Bearer ").map(str::trim)
        && !token.is_empty()
    {
        if state.automation.verify_admin_token(token) {
            return Ok(AutomationActor::Admin);
        }
        return Err(error_response(
            StatusCode::UNAUTHORIZED,
            "INVALID_AUTOMATION_TOKEN",
            "Invalid automation bearer token.",
        ));
    }

    if let Some((_, session)) = state.github.get_session(headers).await {
        return Ok(AutomationActor::Session(session.user.login));
    }

    if !state.automation.auth_required() {
        return Ok(AutomationActor::LocalSingleUser);
    }

    Err(error_response(
        StatusCode::UNAUTHORIZED,
        "AUTOMATION_AUTH_REQUIRED",
        "Authentication is required for automation endpoints.",
    ))
}

fn check_repo_access(actor: &AutomationActor, connected_by: Option<&str>) -> Result<(), Response> {
    match (actor, connected_by) {
        (AutomationActor::Admin | AutomationActor::LocalSingleUser, _) => Ok(()),
        (AutomationActor::Session(_), None) => Ok(()),
        (AutomationActor::Session(user), Some(owner)) if owner.eq_ignore_ascii_case(user) => Ok(()),
        (AutomationActor::Session(_), Some(_)) => Err(error_response(
            StatusCode::FORBIDDEN,
            "REPO_ACCESS_DENIED",
            "You do not have permission to manage this repository.",
        )),
    }
}

fn webhook_source_key(headers: &HeaderMap) -> String {
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
        && let Some(first) = xff.split(',').next().map(str::trim)
        && !first.is_empty()
        && first.len() <= 64
    {
        return first.to_string();
    }
    if let Some(xri) = headers.get("x-real-ip").and_then(|v| v.to_str().ok())
        && !xri.trim().is_empty()
        && xri.trim().len() <= 64
    {
        return xri.trim().to_string();
    }
    "direct".to_string()
}

fn map_automation_err(msg: String) -> Response {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("store") || lower.contains("persistence") {
        error_response(StatusCode::INTERNAL_SERVER_ERROR, "PERSISTENCE_ERROR", msg)
    } else {
        error_response(StatusCode::BAD_REQUEST, "INVALID_AUTOMATION_REPO", msg)
    }
}

async fn github_webhook_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let source_key = webhook_source_key(&headers);
    if state.automation.is_invalid_sig_blocked(&source_key).await {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "WEBHOOK_INVALID_SIG_RATE_LIMITED",
            "Too many invalid webhook signatures from this source. Please retry later.",
        );
    }

    if !state.automation.webhook_configured() {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "WEBHOOK_SECRET_NOT_CONFIGURED",
            "GITHUB_WEBHOOK_SECRET is not configured on the server.",
        );
    }

    let sig_header = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();

    match state.automation.verify_signature(&body, sig_header) {
        Ok(true) => {}
        Ok(false) => {
            state.automation.record_invalid_signature(&source_key).await;
            return error_response(
                StatusCode::UNAUTHORIZED,
                "INVALID_WEBHOOK_SIGNATURE",
                "Webhook HMAC-SHA256 signature verification failed.",
            );
        }
        Err(()) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "WEBHOOK_SECRET_NOT_CONFIGURED",
                "GITHUB_WEBHOOK_SECRET is not configured on the server.",
            );
        }
    }

    // Separate valid-delivery rate bucket cannot be exhausted by invalid-signature floods.
    if !state.automation.allow_valid_delivery().await {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "WEBHOOK_RATE_LIMITED",
            "Valid webhook delivery rate limit exceeded. Please retry later.",
        );
    }

    let delivery_id = headers
        .get("x-github-delivery")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .unwrap_or_default();
    if delivery_id.is_empty()
        || delivery_id.len() > 128
        || delivery_id.chars().any(char::is_control)
    {
        return error_response(
            StatusCode::BAD_REQUEST,
            "INVALID_DELIVERY_ID",
            "Missing or invalid X-GitHub-Delivery header.",
        );
    }

    let event = headers
        .get("x-github-event")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .unwrap_or_default();
    if event.is_empty() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "MISSING_EVENT_HEADER",
            "Missing X-GitHub-Event header.",
        );
    }

    // Read-only duplicate check before parsing.
    if state.automation.is_duplicate_delivery(delivery_id).await {
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": "duplicate",
                "delivery_id": delivery_id,
            })),
        )
            .into_response();
    }

    // Parse & validate payload BEFORE consuming the delivery ID.
    let parsed = match crate::automation::parse_webhook_event(event, &body) {
        Ok(p) => p,
        Err(msg) => {
            return error_response(StatusCode::BAD_REQUEST, "INVALID_WEBHOOK_PAYLOAD", msg);
        }
    };

    // Consume delivery ID only after signature, headers, and payload all validated.
    if !state.automation.record_delivery(delivery_id).await {
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": "duplicate",
                "delivery_id": delivery_id,
            })),
        )
            .into_response();
    }

    match parsed {
        ParsedWebhookEvent::Ping => (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": "pong",
                "delivery_id": delivery_id,
            })),
        )
            .into_response(),
        ParsedWebhookEvent::Ignored { reason } => (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": "ignored",
                "reason": reason,
                "delivery_id": delivery_id,
            })),
        )
            .into_response(),
        ParsedWebhookEvent::Analyze {
            owner,
            repo,
            branch,
            event_type,
            pr_number,
            base_sha,
            target_sha,
        } => {
            let Some(monitored) = state.automation.get_repo(&owner, &repo).await else {
                return (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "status": "ignored",
                        "reason": format!("Repository '{owner}/{repo}' is not connected for automation."),
                        "delivery_id": delivery_id,
                    })),
                )
                    .into_response();
            };
            if !monitored.enabled {
                return (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "status": "ignored",
                        "reason": format!("Automatic analysis is disabled for '{owner}/{repo}'."),
                        "delivery_id": delivery_id,
                    })),
                )
                    .into_response();
            }
            if !AutomationState::branch_matches(&monitored, &branch) {
                return (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "status": "ignored",
                        "reason": format!("Branch '{branch}' is not in monitored branches for '{owner}/{repo}'."),
                        "delivery_id": delivery_id,
                    })),
                )
                    .into_response();
            }

            match state
                .automation
                .enqueue_job(
                    state.github.clone(),
                    &owner,
                    &repo,
                    &branch,
                    &event_type,
                    pr_number,
                    &base_sha,
                    &target_sha,
                    Some(delivery_id.to_string()),
                    true,
                )
                .await
            {
                Ok((job, true)) => (
                    StatusCode::ACCEPTED,
                    Json(serde_json::json!({
                        "status": "queued",
                        "job_id": job.id,
                        "job": job,
                    })),
                )
                    .into_response(),
                Ok((job, false)) => (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "status": "duplicate_job",
                        "job_id": job.id,
                        "job": job,
                    })),
                )
                    .into_response(),
                Err(msg) => map_automation_err(msg),
            }
        }
    }
}

async fn automation_status_handler(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(resp) = authorize_automation(&state, &headers).await {
        return resp;
    }
    (StatusCode::OK, Json(state.automation.status_dto().await)).into_response()
}

async fn automation_list_repos_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    let repos: Vec<_> = state
        .automation
        .list_repos()
        .await
        .into_iter()
        .filter(|r| check_repo_access(&actor, r.connected_by.as_deref()).is_ok())
        .collect();
    (
        StatusCode::OK,
        Json(serde_json::json!({ "repositories": repos })),
    )
        .into_response()
}

async fn automation_connect_repo_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<ConnectRepoRequest>, JsonRejection>,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    let Json(body) = match payload {
        Ok(b) => b,
        Err(rej) => return map_json_rejection(rej),
    };
    let resolve_req = GitHubDiscoverApiRequest {
        repo_url: body.repo_url,
        owner: body.owner,
        repo: body.repo,
        branch: None,
    };
    let (owner, repo) = match resolve_owner_repo(&resolve_req) {
        Ok(pair) => pair,
        Err(err) => return map_github_error(err),
    };

    if let Some(existing) = state.automation.get_repo(&owner, &repo).await
        && let Err(resp) = check_repo_access(&actor, existing.connected_by.as_deref())
    {
        return resp;
    }

    let session_user = match actor {
        AutomationActor::Session(login) => Some(login),
        _ => None,
    };

    match state
        .automation
        .connect_repo(
            owner,
            repo,
            body.enabled,
            body.monitored_branches,
            session_user,
        )
        .await
    {
        Ok(entry) => (StatusCode::CREATED, Json(entry)).into_response(),
        Err(msg) => map_automation_err(msg),
    }
}

async fn automation_update_repo_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
    payload: Result<Json<UpdateRepoRequest>, JsonRejection>,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    let Json(body) = match payload {
        Ok(b) => b,
        Err(rej) => return map_json_rejection(rej),
    };
    if let Err(err) = github::validate_repo_segment(&owner, "owner") {
        return map_github_error(err);
    }
    if let Err(err) = github::validate_repo_segment(&repo, "repo") {
        return map_github_error(err);
    }
    if let Some(existing) = state.automation.get_repo(&owner, &repo).await
        && let Err(resp) = check_repo_access(&actor, existing.connected_by.as_deref())
    {
        return resp;
    }
    match state
        .automation
        .update_repo(&owner, &repo, body.enabled, body.monitored_branches)
        .await
    {
        Ok(Some(updated)) => (StatusCode::OK, Json(updated)).into_response(),
        Ok(None) => error_response(
            StatusCode::NOT_FOUND,
            "REPO_NOT_CONNECTED",
            format!("Repository '{owner}/{repo}' is not connected for automation."),
        ),
        Err(msg) => map_automation_err(msg),
    }
}

async fn automation_disconnect_repo_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if let Some(existing) = state.automation.get_repo(&owner, &repo).await
        && let Err(resp) = check_repo_access(&actor, existing.connected_by.as_deref())
    {
        return resp;
    }
    match state.automation.disconnect_repo(&owner, &repo).await {
        Ok(true) => (
            StatusCode::OK,
            Json(serde_json::json!({ "disconnected": true })),
        )
            .into_response(),
        Ok(false) => error_response(
            StatusCode::NOT_FOUND,
            "REPO_NOT_CONNECTED",
            format!("Repository '{owner}/{repo}' is not connected for automation."),
        ),
        Err(msg) => map_automation_err(msg),
    }
}

async fn automation_manual_analyze_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((owner, repo)): Path<(String, String)>,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if let Err(err) = github::validate_repo_segment(&owner, "owner") {
        return map_github_error(err);
    }
    if let Err(err) = github::validate_repo_segment(&repo, "repo") {
        return map_github_error(err);
    }
    let Some(monitored) = state.automation.get_repo(&owner, &repo).await else {
        return error_response(
            StatusCode::NOT_FOUND,
            "REPO_NOT_CONNECTED",
            format!("Repository '{owner}/{repo}' is not connected for automation."),
        );
    };
    if let Err(resp) = check_repo_access(&actor, monitored.connected_by.as_deref()) {
        return resp;
    }
    let branch_opt = monitored.monitored_branches.first().map(String::as_str);
    let session = state.github.get_session(&headers).await.map(|(_, s)| s);
    let discovery = match state
        .github
        .discover_repo(session.as_ref(), &owner, &repo, branch_opt)
        .await
    {
        Ok(d) => d,
        Err(err) => return map_github_error(err),
    };
    let Some(auto_cmp) = discovery.auto_comparison else {
        return error_response(
            StatusCode::CONFLICT,
            "NO_AUTOMATIC_COMPARISON",
            if discovery.is_merge_commit {
                "Latest commit is a merge commit; explicit parent selection is required in Analyze Repo."
            } else {
                "Repository does not have two consecutive commits on the selected branch."
            },
        );
    };

    match state
        .automation
        .enqueue_job(
            state.github.clone(),
            &owner,
            &repo,
            &discovery.selected_branch,
            "manual",
            None,
            &auto_cmp.base_commit.hash,
            &auto_cmp.target_commit.hash,
            None,
            true,
        )
        .await
    {
        Ok((job, true)) => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({ "status": "queued", "job": job })),
        )
            .into_response(),
        Ok((job, false)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "duplicate_job", "job": job })),
        )
            .into_response(),
        Err(msg) => map_automation_err(msg),
    }
}

async fn automation_list_jobs_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListJobsQuery>,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    let status_filter = match query.status.as_deref() {
        Some(s) if !s.trim().is_empty() => match parse_job_status(s) {
            Some(st) => Some(st),
            None => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "INVALID_JOB_STATUS",
                    "Valid status values: pending, running, completed, failed, cancelled.",
                );
            }
        },
        _ => None,
    };
    let all_jobs = state
        .automation
        .list_jobs(query.repo.as_deref(), status_filter)
        .await;
    let mut visible = Vec::with_capacity(all_jobs.len());
    for job in all_jobs {
        let owner_opt = state
            .automation
            .get_repo(&job.owner, &job.repo)
            .await
            .and_then(|r| r.connected_by);
        if check_repo_access(&actor, owner_opt.as_deref()).is_ok() {
            visible.push(job);
        }
    }
    (StatusCode::OK, Json(serde_json::json!({ "jobs": visible }))).into_response()
}

async fn automation_get_job_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    let Some(job) = state.automation.get_job(&id).await else {
        return error_response(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job not found.");
    };
    if let Some(repo) = state.automation.get_repo(&job.owner, &job.repo).await
        && let Err(resp) = check_repo_access(&actor, repo.connected_by.as_deref())
    {
        return resp;
    }
    (StatusCode::OK, Json(job)).into_response()
}

async fn automation_cancel_job_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if let Some(job) = state.automation.get_job(&id).await
        && let Some(repo) = state.automation.get_repo(&job.owner, &job.repo).await
        && let Err(resp) = check_repo_access(&actor, repo.connected_by.as_deref())
    {
        return resp;
    }
    match state.automation.cancel_job(&id).await {
        Ok(Some(job)) => (StatusCode::OK, Json(job)).into_response(),
        Ok(None) => error_response(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job not found."),
        Err(msg) => map_automation_err(msg),
    }
}

async fn automation_retry_job_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let actor = match authorize_automation(&state, &headers).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    if let Some(job) = state.automation.get_job(&id).await
        && let Some(repo) = state.automation.get_repo(&job.owner, &job.repo).await
        && let Err(resp) = check_repo_access(&actor, repo.connected_by.as_deref())
    {
        return resp;
    }
    match state.automation.retry_job(state.github.clone(), &id).await {
        Ok(Some(job)) => (StatusCode::ACCEPTED, Json(job)).into_response(),
        Ok(None) => error_response(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job not found."),
        Err(msg) => map_automation_err(msg),
    }
}
