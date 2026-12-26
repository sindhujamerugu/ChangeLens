// TypeScript mirrors of the Rust API DTOs in src/api.rs.

export interface HealthResponse {
  status: string;
  version: string;
}

export interface GitHubUserDto {
  login: string;
  avatar_url: string;
}

export interface GitHubStatusResponse {
  oauth_configured: boolean;
  oauth_config_error: string | null;
  connected: boolean;
  user: GitHubUserDto | null;
}

export interface GitHubRepoSummaryDto {
  owner: string;
  name: string;
  full_name: string;
  html_url: string;
  default_branch: string;
  private: boolean;
  description: string | null;
  language: string | null;
  pushed_at: string | null;
}

export interface GitHubRepoListResponse {
  repositories: GitHubRepoSummaryDto[];
  page: number;
  per_page: number;
  has_next: boolean;
}

export interface GitHubBranchDto {
  name: string;
  head_sha: string;
  is_default: boolean;
}

export interface GitHubCommitDto {
  hash: string;
  short_hash: string;
  summary: string;
  author: string;
  timestamp: string;
  parent_hashes: string[];
  is_merge: boolean;
  is_initial: boolean;
}

export interface GitHubAutoComparisonDto {
  base_commit: GitHubCommitDto;
  target_commit: GitHubCommitDto;
  label: string;
}

export interface GitHubRepoDiscoveryResponse {
  repository: GitHubRepoSummaryDto;
  selected_branch: string;
  branches: GitHubBranchDto[];
  is_empty: boolean;
  latest_commit: GitHubCommitDto | null;
  immediate_parents: GitHubCommitDto[];
  is_merge_commit: boolean;
  requires_parent_selection: boolean;
  auto_comparison: GitHubAutoComparisonDto | null;
  warnings: string[];
}

export interface GitHubAnalyzeRequest {
  owner: string;
  repo: string;
  branch: string;
  base_sha: string;
  target_sha: string;
  include_graph?: boolean;
  include_risk?: boolean;
}

export interface RepoDiscoverRequest {
  repo_path: string;
  max_commits?: number;
}

export interface CommitInfoDto {
  hash: string;
  short_hash: string;
  summary: string;
  author: string;
  timestamp: number;
  parent_hashes: string[];
  is_merge: boolean;
  is_initial: boolean;
}

export interface BranchInfoDto {
  name: string;
  is_head: boolean;
  head_hash: string;
  head_short_hash: string;
  head_summary: string;
  parent_hash: string | null;
  parent_short_hash: string | null;
  parent_summary: string | null;
}

export interface SuggestedComparisonDto {
  base_hash: string;
  base_short_hash: string;
  base_summary: string;
  target_hash: string;
  target_short_hash: string;
  target_summary: string;
  label: string;
  is_merge_commit: boolean;
}

export interface RepoDiscoveryResponse {
  repo_name: string;
  repo_path: string;
  is_empty: boolean;
  current_branch: string | null;
  detached_head: boolean;
  head_commit: CommitInfoDto | null;
  branches: BranchInfoDto[];
  recent_commits: CommitInfoDto[];
  working_tree_dirty: boolean;
  working_tree_changed_count: number;
  suggested_comparison: SuggestedComparisonDto | null;
  warnings: string[];
}

// ---------------------------------------------------------------------------
// Phase 5 — GitHub Automation & Background Job Types
// ---------------------------------------------------------------------------

export type JobStatusDto =
  | "pending"
  | "running"
  | "completed"
  | "failed"
  | "cancelled";

export interface JobResultSummaryDto {
  risk_v1_score: number | null;
  risk_v1_level: string;
  risk_v2_score: number | null;
  risk_v2_category: string;
  guardrail_applied: string | null;
  confidence_pct: number | null;
  confidence_band: string;
  changed_files: number;
  changed_functions: number;
  direct_impacted: number;
  indirect_impacted: number;
  resolved_call_sites: number;
  internal_unresolved_call_sites: number;
  unsupported_call_sites: number;
  external_call_sites: number;
  unsupported_files: number;
  syntax_error_files: number;
  summary_explanation: string;
}

export interface AnalysisJobDto {
  id: string;
  repo_key: string;
  owner: string;
  repo: string;
  branch: string;
  event_type: string;
  pr_number: number | null;
  base_sha: string;
  target_sha: string;
  delivery_id: string | null;
  status: JobStatusDto;
  attempts: number;
  max_attempts: number;
  created_at_secs: number;
  started_at_secs: number | null;
  finished_at_secs: number | null;
  error: string | null;
  result_summary: JobResultSummaryDto | null;
}

export interface MonitoredRepoDto {
  owner: string;
  repo: string;
  full_name: string;
  repo_key: string;
  html_url: string;
  enabled: boolean;
  monitored_branches: string[];
  connected_by: string | null;
  connected_at_secs: number;
  last_event_at_secs: number | null;
  last_delivery_id: string | null;
  last_analyzed_sha: string | null;
  last_job_status: JobStatusDto | null;
  last_job_id: string | null;
  last_risk_score: number | null;
  last_risk_category: string | null;
  last_confidence_pct: number | null;
  last_confidence_band: string | null;
  last_error: string | null;
}

export interface AutomationStatusDto {
  webhook_configured: boolean;
  monitored_repo_count: number;
  enabled_repo_count: number;
  pending_jobs: number;
  running_jobs: number;
  completed_jobs: number;
  failed_jobs: number;
  cancelled_jobs: number;
  tracked_deliveries: number;
}

export interface AnalyzeApiRequest {
  repo_path: string;
  base_ref: string;
  target_ref: string;
  include_graph?: boolean;
  include_risk?: boolean;
}

export type ApiErrorCode =
  | "INVALID_JSON"
  | "PAYLOAD_TOO_LARGE"
  | "UNSUPPORTED_MEDIA_TYPE"
  | "INVALID_REQUEST"
  | "INVALID_REPO_PATH"
  | "INVALID_GIT_REF"
  | "MISSING_GIT_OBJECT"
  | "ANALYSIS_ERROR"
  | "INTERNAL_ERROR"
  | "SERVER_SHUTTING_DOWN";

export interface ErrorResponse {
  error: {
    code: ApiErrorCode | string;
    message: string;
  };
}

export interface AnalyzeApiResponse {
  metadata: MetadataDto;
  /** Explicit language-support and unsupported-file coverage report. */
  analysis_coverage?: AnalysisCoverageDto;
  changed_files: ChangedFileDto[];
  changed_functions: ChangedFunctionDto[];
  graph_stats: GraphStatsDto | null;
  matched_changed_functions: MatchedChangedFunctionDto[];
  directly_impacted: ImpactedFunctionDto[];
  indirectly_impacted: ImpactedFunctionDto[];
  /** Optional additive list of all verified caller → callee edges in the target graph. */
  resolved_edges?: ResolvedEdgeDto[];
  unresolved_calls: UnresolvedCallDto[];
  skipped_changes: SkippedChangeDto[];
  module_diagnostics: ModuleDiagnosticDto[];
  risk_assessment: RiskAssessmentDto | null;
  caveats: string[];
}

export type AnalysisStatus =
  | "NoChanges"
  | "NoSupportedFiles"
  | "Partial"
  | "Complete";

export interface UnsupportedChangedFileDto {
  old_path: string;
  new_path: string;
  status: "Added" | "Modified" | "Deleted" | "Renamed";
  extension: string;
  detected_language: string;
  reason: string;
}

export interface LanguageFileCountDto {
  language: string;
  changed_count: number;
  analyzed_count: number;
  unsupported_count: number;
}

export interface AnalysisDiagnosticDto {
  file: string;
  stage: string;
  category: string;
  message: string;
}

export interface AnalysisCoverageDto {
  analysis_status: AnalysisStatus;
  supported_languages: string[];
  total_changed_files: number;
  analyzed_file_count: number;
  unsupported_file_count: number;
  language_counts: LanguageFileCountDto[];
  unsupported_files: UnsupportedChangedFileDto[];
  diagnostics?: AnalysisDiagnosticDto[];
}

export interface MetadataDto {
  version: string;
  repo_path: string;
  base_ref: string;
  target_ref: string;
  snapshot_ref: string | null;
  any_changed_files: boolean;
  total_changed_functions: number;
  files_with_function_hits: number;
}

export interface LineRangeDto {
  start: number;
  end: number;
}

export interface ChangedFileDto {
  old_path: string;
  new_path: string;
  status: "Added" | "Modified" | "Deleted" | "Renamed";
  old_ranges: LineRangeDto[];
  new_ranges: LineRangeDto[];
  warnings: string[];
}

export interface ChangedFunctionDto {
  file: string;
  name: string;
  change_kind: "Added" | "Modified" | "Deleted";
}

export interface ResolutionMetricsDto {
  total_call_sites: number;
  resolved_call_sites: number;
  ambiguous_call_sites: number;
  unsupported_call_sites: number;
  unresolved_call_sites: number;
  external_call_sites?: number;
  internal_unresolved_call_sites?: number;
  resolution_ratio_pct: number | null;
}

export interface GraphStatsDto {
  crate_root_count: number;
  node_count: number;
  edge_count: number;
  unresolved_call_count: number;
  skipped_change_count: number;
  resolution_metrics?: ResolutionMetricsDto;
}

export interface SymbolIdDto {
  display: string;
  crate_root_file: string;
  crate_confidence: "Unowned" | "Conventional" | "Heuristic";
  file: string;
  mod_path: string[];
  impl_context: string;
  fn_name: string;
  fn_def_index: number;
}

export interface CallSiteDto {
  file: string;
  start_line: number;
  start_col: number;
  end_line: number;
  end_col: number;
}

/**
 * Caller-to-callee step in `ImpactedFunctionDto.path_to_changed` (src/impact.rs:363-394):
 * - `path_to_changed[0].caller` is the impacted function itself.
 * - `path_to_changed[i].caller` calls `path_to_changed[i + 1].caller` at `path_to_changed[i].call_site`.
 * - `path_to_changed[last].caller` directly calls a changed function (not included in the array).
 */
export interface CallStepDto {
  caller: SymbolIdDto;
  call_site: CallSiteDto;
}

export interface MatchedChangedFunctionDto {
  file: string;
  fn_name: string;
  start_line: number;
  end_line: number;
  ownership: "Owned" | "Shared" | "Unowned" | "HeuristicCrate" | "JsTsModule";
  match_status: "Confirmed" | "Probable" | "Ambiguous" | "NotFound";
  matched_symbol: SymbolIdDto | null;
  candidates: SymbolIdDto[];
}

export interface ImpactedFunctionDto {
  symbol: SymbolIdDto;
  start_line: number;
  end_line: number;
  hop_distance: number;
  path_to_changed: CallStepDto[];
}

export interface ResolvedEdgeDto {
  caller: SymbolIdDto;
  callee: SymbolIdDto;
  call_site: CallSiteDto;
  resolution_method: "UnambiguousFreeCall" | "SelfMethodOnInherentImpl" | string;
}

export interface UnresolvedCallDto {
  caller: SymbolIdDto;
  callee_name: string;
  path_prefix: string[];
  call_kind: "Free" | "Method" | "Complex";
  call_site: CallSiteDto;
  reason: string;
  candidates: SymbolIdDto[];
}

export interface SkippedChangeDto {
  file: string;
  fn_name: string;
  side: "Old" | "New";
  reason: string;
  candidates: SymbolIdDto[];
}

export interface ModuleDiagnosticDto {
  crate_root_file: string;
  declaring_file: string;
  declared_name: string;
  candidate_paths: [string, string];
  status: string;
}

export interface AnalysisConfidenceDto {
  score_pct: number;
  band: "NONE" | "LOW" | "MEDIUM" | "HIGH";
  language_coverage_pct: number;
  factor_availability_pct: number;
  resolution_ratio_pct: number | null;
  match_completeness_pct: number | null;
  reasons: string[];
  disclaimer: string;
}

export interface RiskDimensionScoreDto {
  kind:
    | "DependencyImpact"
    | "ChangeComplexity"
    | "TestProtection"
    | "ResolutionQuality"
    | string;
  status: "Available" | "Partial" | "Unavailable";
  base_weight: number;
  normalized_score: number | null;
  weighted_contribution: number | null;
  explanation: string;
}

export interface RiskDriverDto {
  dimension: string;
  direction: "INCREASES" | "DECREASES" | "UNCERTAIN";
  contribution_pts: number | null;
  explanation: string;
}

export interface HistoricalValidationDto {
  feasible: boolean;
  commits_inspected: number;
  fix_keyword_commits: number;
  revert_commits: number;
  truncated: boolean;
  summary: string;
}

export interface RiskAssessmentDto {
  disclaimer: string;
  score: number | null;
  level: "Unknown" | "Low" | "Moderate" | "High" | "Critical";
  data_completeness_pct: number;
  factors: RiskFactorDto[];
  summary_facts: RiskSummaryFactsDto;
  caveats: string[];
  risk_category?: "LOW" | "MEDIUM" | "HIGH" | "CRITICAL" | "UNKNOWN" | null;
  intelligence_score?: number | null;
  guardrail_applied?: string | null;
  confidence?: AnalysisConfidenceDto | null;
  dimensions?: RiskDimensionScoreDto[];
  drivers?: RiskDriverDto[];
  summary_explanation?: string | null;
  limitations?: string[];
  historical_validation?: HistoricalValidationDto | null;
}

export interface RiskFactorDto {
  kind:
    | "DependencyFanOut"
    | "ImpactDepth"
    | "CodeChurn"
    | "TestProtection"
    | string;
  nature: "MeasuredFact" | "Heuristic";
  status: "Available" | "Partial" | "Unavailable";
  base_weight: number;
  normalized_score: number | null;
  weighted_contribution: number | null;
  explanation: string;
  evidence: RiskEvidenceDto[];
}

export type RiskEvidenceDto =
  | {
      type: "FanOut";
      unique_impacted_count: number;
      direct_impacted_count: number;
      indirect_impacted_count: number;
    }
  | {
      type: "Depth";
      max_impact_depth: number;
      witness_caller: SymbolIdDto | null;
      witness_path: CallStepDto[];
    }
  | {
      type: "FileChurn";
      file: string;
      distinct_commit_count: number;
      window_days: number;
      commits_inspected: number;
      truncated: boolean;
      churn_status: "Complete" | "Partial" | "InsufficientHistory";
    }
  | {
      type: "TestProtection";
      has_inline_tests: boolean;
      associated_integration_test_files: string[];
      repo_has_tests: boolean;
      disclaimer: string;
    }
  | {
      type: "Unavailable";
      reason: string;
    };

export interface RiskSummaryFactsDto {
  matched_changed_function_count: number;
  changed_file_count: number;
  unique_impacted_function_count: number;
  max_impact_depth: number;
  unresolved_call_count: number;
  skipped_change_count: number;
}
