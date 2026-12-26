//! Shared, deterministic ChangeLens analysis pipeline (Phases 1–3).
//!
//! Reused identically by both the CLI binary (`src/main.rs`) and the Axum
//! REST API (`src/api.rs`). Performs zero formatting and zero network I/O.

use crate::{diff, git, graph, impact, lang_js, parser, scorer};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

/// Supported static-analyzer language identifiers reported in coverage output.
pub const SUPPORTED_LANGUAGES: &[&str] = &["rust", "javascript", "typescript"];

/// High-level honesty status for how much of a commit diff was actually analyzed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisStatus {
    /// Zero files changed between base and target refs.
    NoChanges,
    /// Files changed, but zero changed files matched a supported analyzer.
    NoSupportedFiles,
    /// Some changed files were analyzed and some were unsupported/unanalyzed.
    Partial,
    /// Every changed file matched a supported static analyzer.
    Complete,
}

/// One changed file skipped because no static analyzer supports its language/type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedChangedFile {
    pub old_path: String,
    pub new_path: String,
    pub status: git::DiffStatus,
    pub extension: String,
    pub detected_language: String,
    pub reason: String,
}

/// Per-language file breakdown across all changed files in the diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageFileCount {
    pub language: String,
    pub changed_count: usize,
    pub analyzed_count: usize,
    pub unsupported_count: usize,
}

/// Structured diagnostic emitted during file reading or parsing so failures
/// are never silently hidden behind empty or partial analysis results.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AnalysisDiagnostic {
    pub file: String,
    pub stage: String,
    pub category: String,
    pub message: String,
}

/// Explicit analysis-coverage summary so unsupported files are never hidden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisCoverage {
    pub analysis_status: AnalysisStatus,
    pub supported_languages: Vec<String>,
    pub total_changed_files: usize,
    pub analyzed_file_count: usize,
    pub unsupported_file_count: usize,
    pub language_counts: Vec<LanguageFileCount>,
    pub unsupported_files: Vec<UnsupportedChangedFile>,
    pub diagnostics: Vec<AnalysisDiagnostic>,
}

/// Classify a repo-relative path into `(extension, language_name, is_supported)`.
pub fn classify_file_language(path: &str) -> (String, String, bool) {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".d.ts") || lower.ends_with(".d.mts") || lower.ends_with(".d.cts") {
        let ext = if lower.ends_with(".d.mts") {
            "d.mts"
        } else if lower.ends_with(".d.cts") {
            "d.cts"
        } else {
            "d.ts"
        };
        return (ext.to_string(), "typescript-declaration".to_string(), false);
    }
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let (lang, supported) = match ext.as_str() {
        "rs" => ("rust", true),
        "js" | "jsx" | "mjs" | "cjs" => ("javascript", true),
        "ts" | "tsx" | "mts" | "cts" => ("typescript", true),
        "py" | "pyi" => ("python", false),
        "css" | "scss" | "sass" | "less" => ("css", false),
        "html" | "htm" => ("html", false),
        "json" | "jsonc" => ("json", false),
        "md" | "mdx" | "rst" => ("markdown", false),
        "yml" | "yaml" => ("yaml", false),
        "toml" => ("toml", false),
        "sql" => ("sql", false),
        "go" => ("go", false),
        "java" => ("java", false),
        "kt" | "kts" => ("kotlin", false),
        "c" | "h" => ("c", false),
        "cc" | "cpp" | "cxx" | "hpp" => ("cpp", false),
        "svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" => ("asset", false),
        "txt" | "csv" | "env" | "example" | "gitignore" | "ini" | "lock" => ("config", false),
        _ => ("unknown", false),
    };
    (ext, lang.to_string(), supported)
}

fn empty_coverage(status: AnalysisStatus) -> AnalysisCoverage {
    AnalysisCoverage {
        analysis_status: status,
        supported_languages: SUPPORTED_LANGUAGES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        total_changed_files: 0,
        analyzed_file_count: 0,
        unsupported_file_count: 0,
        language_counts: Vec::new(),
        unsupported_files: Vec::new(),
        diagnostics: Vec::new(),
    }
}

/// Input parameters for a single commit-based ChangeLens analysis run.
#[derive(Debug, Clone)]
pub struct AnalyzeRequest {
    pub repo_path: PathBuf,
    pub base_ref: String,
    pub target_ref: String,
    pub include_graph: bool,
    pub include_risk: bool,
}

/// Typed error categories returned by [`analyze`] so callers (CLI or HTTP API)
/// can map failures cleanly without exposing internal stack traces.
#[derive(Debug, Clone)]
pub enum AnalysisError {
    InvalidRequest(String),
    InvalidRepoPath(String),
    InvalidRef(String),
    MissingGitObject(String),
    Internal(String),
}

impl fmt::Display for AnalysisError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnalysisError::InvalidRequest(msg)
            | AnalysisError::InvalidRepoPath(msg)
            | AnalysisError::InvalidRef(msg)
            | AnalysisError::MissingGitObject(msg)
            | AnalysisError::Internal(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for AnalysisError {}

/// Classify an `anyhow::Error` from `git2` into a structured [`AnalysisError`].
fn classify_git_error(err: anyhow::Error) -> AnalysisError {
    let msg = format!("{err:#}");
    let lower = msg.to_lowercase();
    if lower.contains("could not open git repository") {
        AnalysisError::InvalidRepoPath(msg)
    } else if lower.contains("does not exist in this repository")
        || lower.contains("could not resolve")
        || lower.contains("could not be peeled")
    {
        AnalysisError::InvalidRef(msg)
    } else if lower.contains("not found in tree")
        || lower.contains("could not load git object")
        || lower.contains("not a blob")
    {
        AnalysisError::MissingGitObject(msg)
    } else {
        AnalysisError::Internal(msg)
    }
}

/// Changed-function classification for Phase 1 file-level summaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionChangeKind {
    Added,
    Modified,
    Deleted,
}

/// One changed Rust function entry reported by Phase 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFunctionSummary {
    pub name: String,
    pub kind: FunctionChangeKind,
}

/// Collected Phase 1 result for a single changed Rust file.
#[derive(Debug, Clone)]
pub struct FileAnalysis {
    pub file_diff: git::FileDiff,
    pub old_changed: Vec<diff::ChangedFunction>,
    pub new_changed: Vec<diff::ChangedFunction>,
    pub classified_functions: Vec<ChangedFunctionSummary>,
    pub warnings: Vec<String>,
}

/// One verified caller → callee edge exported from the target-snapshot graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedEdgeSummary {
    pub caller_id: parser::SymbolId,
    pub callee_id: parser::SymbolId,
    pub call_site_file: String,
    pub call_site_start_line: u32,
    pub call_site_start_col: u32,
    pub call_site_end_line: u32,
    pub call_site_end_col: u32,
    pub resolution_method: graph::ResolutionMethod,
}

/// Exhaustive, mutually exclusive breakdown of all extracted call sites.
/// Invariant: `total_call_sites == resolved_call_sites + ambiguous_call_sites +
/// unsupported_call_sites + unresolved_call_sites`.
///
/// `external_call_sites` and `internal_unresolved_call_sites` further partition
/// `unresolved_call_sites` (invariant: `unresolved_call_sites == external_call_sites +
/// internal_unresolved_call_sites`) so external package calls are never mistaken
/// for missing internal project dependencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolutionMetrics {
    pub total_call_sites: usize,
    pub resolved_call_sites: usize,
    pub ambiguous_call_sites: usize,
    pub unsupported_call_sites: usize,
    pub unresolved_call_sites: usize,
    pub external_call_sites: usize,
    pub internal_unresolved_call_sites: usize,
    pub resolution_ratio_pct: Option<u8>,
}

impl ResolutionMetrics {
    pub fn compute(resolved_count: usize, unresolved: &[graph::UnresolvedCall]) -> Self {
        Self::compute_with_external(resolved_count, unresolved, 0)
    }

    pub fn compute_with_external(
        resolved_count: usize,
        unresolved: &[graph::UnresolvedCall],
        external_count: usize,
    ) -> Self {
        let mut ambiguous = 0usize;
        let mut unsupported = 0usize;
        let mut other_unresolved = 0usize;
        for u in unresolved {
            match u.reason {
                graph::UnresolvedReason::Ambiguous
                | graph::UnresolvedReason::AmbiguousImportClassification
                | graph::UnresolvedReason::AmbiguousModuleFile => ambiguous += 1,
                graph::UnresolvedReason::ComplexCallee
                | graph::UnresolvedReason::InsideClosure
                | graph::UnresolvedReason::UnsupportedBindingForm
                | graph::UnresolvedReason::FunctionBodyImport
                | graph::UnresolvedReason::HeuristicCrateRoot
                | graph::UnresolvedReason::SharedFileOwnership
                | graph::UnresolvedReason::CrossCrateCallNotSupported
                | graph::UnresolvedReason::NoCrateRootFound => unsupported += 1,
                _ => other_unresolved += 1,
            }
        }
        let external = external_count.min(other_unresolved);
        let internal_unresolved = other_unresolved.saturating_sub(external);
        let total = resolved_count + ambiguous + unsupported + other_unresolved;
        // Resolution ratio for non-external calls (external package calls are excluded
        // so library-heavy repos are not penalized as unresolvable internal code).
        let internal_total = resolved_count + ambiguous + unsupported + internal_unresolved;
        let ratio = if internal_total > 0 {
            Some(
                (((resolved_count as u64 * 100) + (internal_total as u64 / 2))
                    / internal_total as u64)
                    .min(100) as u8,
            )
        } else {
            None
        };
        ResolutionMetrics {
            total_call_sites: total,
            resolved_call_sites: resolved_count,
            ambiguous_call_sites: ambiguous,
            unsupported_call_sites: unsupported,
            unresolved_call_sites: other_unresolved,
            external_call_sites: external,
            internal_unresolved_call_sites: internal_unresolved,
            resolution_ratio_pct: ratio,
        }
    }
}

/// Complete Phase 2 graph + impact result bundle.
#[derive(Debug)]
pub struct Phase2Analysis {
    pub snapshot_ref: String,
    pub crate_root_count: usize,
    pub node_count: usize,
    pub edge_count: usize,
    pub resolution_metrics: ResolutionMetrics,
    pub resolved_edges: Vec<ResolvedEdgeSummary>,
    pub ownership_map: BTreeMap<String, graph::FileOwnership>,
    pub match_entries: Vec<(impact::ChangedFunctionRef, impact::MatchResult)>,
    pub impact_result: impact::ImpactResult,
    pub all_skipped: Vec<impact::SkippedChanged>,
    pub module_diagnostics: Vec<graph::ModuleDiagnostic>,
}

/// Complete Phase 3 risk assessment bundle.
#[derive(Debug)]
pub struct Phase3Analysis {
    pub assessment: scorer::RiskAssessment,
    pub intelligence: Option<scorer::RiskIntelligenceReport>,
    pub collection_caveats: Vec<String>,
}

/// Structured output of a single [`analyze`] call.
#[derive(Debug)]
pub struct AnalysisReport {
    pub repo_path: PathBuf,
    pub base_ref: String,
    pub target_ref: String,
    pub any_changed_files: bool,
    pub coverage: AnalysisCoverage,
    pub files: Vec<FileAnalysis>,
    pub total_changed_functions: usize,
    pub files_with_function_hits: usize,
    pub phase2: Option<Phase2Analysis>,
    pub phase3: Option<Phase3Analysis>,
}

/// Validate request fields before opening the repository.
pub fn validate_request(req: &AnalyzeRequest) -> Result<(), AnalysisError> {
    if req.base_ref.trim().is_empty() {
        return Err(AnalysisError::InvalidRequest(
            "base_ref must not be empty".to_string(),
        ));
    }
    if req.target_ref.trim().is_empty() {
        return Err(AnalysisError::InvalidRequest(
            "target_ref must not be empty".to_string(),
        ));
    }
    if req.base_ref.chars().any(char::is_control) {
        return Err(AnalysisError::InvalidRequest(
            "base_ref must not contain control characters".to_string(),
        ));
    }
    if req.target_ref.chars().any(char::is_control) {
        return Err(AnalysisError::InvalidRequest(
            "target_ref must not contain control characters".to_string(),
        ));
    }
    if req.repo_path.as_os_str().is_empty() {
        return Err(AnalysisError::InvalidRepoPath(
            "repo_path must not be empty".to_string(),
        ));
    }
    if req
        .repo_path
        .to_string_lossy()
        .chars()
        .any(char::is_control)
    {
        return Err(AnalysisError::InvalidRepoPath(
            "repo_path must not contain control characters".to_string(),
        ));
    }
    if !req.repo_path.exists() {
        return Err(AnalysisError::InvalidRepoPath(format!(
            "Repository path does not exist: {}",
            req.repo_path.display()
        )));
    }
    if !req.repo_path.is_dir() {
        return Err(AnalysisError::InvalidRepoPath(format!(
            "Repository path is not a directory: {}",
            req.repo_path.display()
        )));
    }
    Ok(())
}

/// Run the existing Phase 1, Phase 2, and Phase 3 ChangeLens pipeline.
///
/// Reads exclusively from committed Git objects — never modifies the repository
/// or reads uncommitted working-tree source files.
pub fn analyze(req: &AnalyzeRequest) -> Result<AnalysisReport, AnalysisError> {
    validate_request(req)?;

    // --- 1. Phase 1: Collect changed files from Git ------------------------
    let file_diffs = git::get_changed_files(&req.repo_path, &req.base_ref, &req.target_ref)
        .map_err(classify_git_error)?;

    if file_diffs.is_empty() {
        return Ok(AnalysisReport {
            repo_path: req.repo_path.clone(),
            base_ref: req.base_ref.clone(),
            target_ref: req.target_ref.clone(),
            any_changed_files: false,
            coverage: empty_coverage(AnalysisStatus::NoChanges),
            files: Vec::new(),
            total_changed_functions: 0,
            files_with_function_hits: 0,
            phase2: None,
            phase3: None,
        });
    }

    let total_changed_files = file_diffs.len();
    let mut lang_buckets: BTreeMap<String, LanguageFileCount> = BTreeMap::new();
    let mut unsupported_files: Vec<UnsupportedChangedFile> = Vec::new();
    let mut files: Vec<FileAnalysis> = Vec::new();
    let mut total_changed_functions: usize = 0;
    let mut files_with_function_hits: usize = 0;

    for file_diff in file_diffs {
        let is_rust_new = file_diff.new_path.ends_with(".rs");
        let is_rust_old = file_diff.old_path.ends_with(".rs");
        let is_js_new =
            !file_diff.new_path.is_empty() && git::is_js_ts_source_path(&file_diff.new_path);
        let is_js_old =
            !file_diff.old_path.is_empty() && git::is_js_ts_source_path(&file_diff.old_path);
        let is_supported = is_rust_new || is_rust_old || is_js_new || is_js_old;

        let primary_path = if !file_diff.new_path.is_empty() {
            &file_diff.new_path
        } else {
            &file_diff.old_path
        };
        let (ext, detected_lang, _) = classify_file_language(primary_path);
        let bucket = lang_buckets
            .entry(detected_lang.clone())
            .or_insert_with(|| LanguageFileCount {
                language: detected_lang.clone(),
                changed_count: 0,
                analyzed_count: 0,
                unsupported_count: 0,
            });
        bucket.changed_count += 1;

        if !is_supported {
            bucket.unsupported_count += 1;
            let ext_label = if ext.is_empty() {
                "(no extension)".to_string()
            } else {
                format!(".{ext}")
            };
            let reason = if detected_lang == "typescript-declaration" {
                "TypeScript declaration files (.d.ts) contain no runtime function bodies."
                    .to_string()
            } else {
                format!(
                    "File type '{ext_label}' ({detected_lang}) is not currently supported by ChangeLens static analyzers."
                )
            };
            unsupported_files.push(UnsupportedChangedFile {
                old_path: file_diff.old_path.clone(),
                new_path: file_diff.new_path.clone(),
                status: file_diff.status.clone(),
                extension: ext,
                detected_language: detected_lang,
                reason,
            });
            continue;
        }
        bucket.analyzed_count += 1;

        let mut old_changed: Vec<diff::ChangedFunction> = Vec::new();
        let mut new_changed: Vec<diff::ChangedFunction> = Vec::new();
        let mut old_hits: BTreeSet<String> = BTreeSet::new();
        let mut new_hits: BTreeSet<String> = BTreeSet::new();
        let mut warnings: Vec<String> = Vec::new();

        if !file_diff.old_ranges.is_empty() && (is_rust_old || is_js_old) {
            match git::read_blob(&req.repo_path, &req.base_ref, &file_diff.old_path) {
                Ok(source) => {
                    let parsed_fns = if is_rust_old {
                        parser::extract_functions(&source)
                    } else {
                        lang_js::extract_functions(&source, &file_diff.old_path)
                    };
                    match parsed_fns {
                        Ok(functions) => {
                            old_changed =
                                diff::find_changed_functions(&functions, &file_diff.old_ranges);
                            for f in &old_changed {
                                old_hits.insert(f.name.clone());
                            }
                        }
                        Err(e) => warnings.push(format!("Could not parse old version: {e}")),
                    }
                }
                Err(e) => warnings.push(format!("Could not read old blob: {e}")),
            }
        }

        if !file_diff.new_ranges.is_empty() && (is_rust_new || is_js_new) {
            match git::read_blob(&req.repo_path, &req.target_ref, &file_diff.new_path) {
                Ok(source) => {
                    let parsed_fns = if is_rust_new {
                        parser::extract_functions(&source)
                    } else {
                        lang_js::extract_functions(&source, &file_diff.new_path)
                    };
                    match parsed_fns {
                        Ok(functions) => {
                            new_changed =
                                diff::find_changed_functions(&functions, &file_diff.new_ranges);
                            for f in &new_changed {
                                new_hits.insert(f.name.clone());
                            }
                        }
                        Err(e) => warnings.push(format!("Could not parse new version: {e}")),
                    }
                }
                Err(e) => warnings.push(format!("Could not read new blob: {e}")),
            }
        }

        let all_names: BTreeSet<&String> = old_hits.iter().chain(new_hits.iter()).collect();
        let mut classified_functions: Vec<ChangedFunctionSummary> = Vec::new();
        for name in &all_names {
            let kind = match (old_hits.contains(*name), new_hits.contains(*name)) {
                (true, true) => FunctionChangeKind::Modified,
                (true, false) => FunctionChangeKind::Deleted,
                (false, true) => FunctionChangeKind::Added,
                (false, false) => unreachable!(),
            };
            classified_functions.push(ChangedFunctionSummary {
                name: (*name).clone(),
                kind,
            });
        }

        if !classified_functions.is_empty() {
            total_changed_functions += classified_functions.len();
            files_with_function_hits += 1;
        }

        files.push(FileAnalysis {
            file_diff,
            old_changed,
            new_changed,
            classified_functions,
            warnings,
        });
    }

    let analyzed_file_count = files.len();
    let unsupported_file_count = unsupported_files.len();
    let analysis_status = if analyzed_file_count == 0 {
        AnalysisStatus::NoSupportedFiles
    } else if unsupported_file_count > 0 {
        AnalysisStatus::Partial
    } else {
        AnalysisStatus::Complete
    };
    let mut coverage_diagnostics: Vec<AnalysisDiagnostic> = Vec::new();
    for fa in &files {
        let path = if !fa.file_diff.new_path.is_empty() {
            &fa.file_diff.new_path
        } else {
            &fa.file_diff.old_path
        };
        for w in &fa.warnings {
            let category = if w.to_lowercase().contains("blob") {
                "UnreadableFile"
            } else {
                "ParseError"
            };
            coverage_diagnostics.push(AnalysisDiagnostic {
                file: path.clone(),
                stage: "phase1_extract".to_string(),
                category: category.to_string(),
                message: w.clone(),
            });
        }
    }
    coverage_diagnostics.sort();

    let mut coverage = AnalysisCoverage {
        analysis_status,
        supported_languages: SUPPORTED_LANGUAGES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        total_changed_files,
        analyzed_file_count,
        unsupported_file_count,
        language_counts: lang_buckets.into_values().collect(),
        unsupported_files,
        diagnostics: coverage_diagnostics,
    };

    if !req.include_graph {
        return Ok(AnalysisReport {
            repo_path: req.repo_path.clone(),
            base_ref: req.base_ref.clone(),
            target_ref: req.target_ref.clone(),
            any_changed_files: true,
            coverage,
            files,
            total_changed_functions,
            files_with_function_hits,
            phase2: None,
            phase3: None,
        });
    }

    // --- 2. Phase 2: Dependency graph & reverse BFS impact -----------------
    let rs_files =
        git::list_rs_files(&req.repo_path, &req.target_ref).map_err(classify_git_error)?;
    let js_ts_files =
        git::list_js_ts_files(&req.repo_path, &req.target_ref).map_err(classify_git_error)?;

    // Keep the Rust R14/R15 graph pipeline completely untouched.
    let (crate_roots, ownership_map, mut mod_diagnostics, mut bundle) = if !rs_files.is_empty() {
        let roots = graph::discover_crate_roots(&rs_files);
        let (ownership, diags) =
            graph::resolve_module_ownership(&req.repo_path, &req.target_ref, &rs_files, &roots)
                .map_err(classify_git_error)?;
        let g = graph::build_graph(&req.repo_path, &req.target_ref).map_err(classify_git_error)?;
        (roots, ownership, diags, g)
    } else {
        (
            Vec::new(),
            BTreeMap::new(),
            Vec::new(),
            graph::GraphBundle {
                graph: graph::FunctionGraph::new(),
                node_lookup: BTreeMap::new(),
                unresolved_calls: Vec::new(),
                snapshot_ref: req.target_ref.clone(),
            },
        )
    };

    // Merge separate JS/JSX/TS/TSX conservative graph into the unified GraphBundle.
    let mut external_call_count: usize = 0;
    if !js_ts_files.is_empty() {
        let js_data = lang_js::build_js_ts_graph(&req.repo_path, &req.target_ref, &js_ts_files)
            .map_err(classify_git_error)?;
        external_call_count = js_data.external_call_count;
        for d in js_data.diagnostics {
            coverage.diagnostics.push(AnalysisDiagnostic {
                file: d.file,
                stage: d.stage,
                category: d.category,
                message: d.message,
            });
        }
        coverage.diagnostics.sort();
        for node in js_data.nodes {
            if !bundle.node_lookup.contains_key(&node.id) {
                let id = node.id.clone();
                let idx = bundle.graph.add_node(node);
                bundle.node_lookup.insert(id, idx);
            }
        }
        for (caller_id, callee_id, edge) in js_data.edges {
            if let (Some(&src), Some(&dst)) = (
                bundle.node_lookup.get(&caller_id),
                bundle.node_lookup.get(&callee_id),
            ) {
                bundle.graph.add_edge(src, dst, edge);
            }
        }
        bundle.unresolved_calls.extend(js_data.unresolved_calls);
        bundle.unresolved_calls.sort_by(|a, b| {
            (
                &a.call_site_file,
                a.call_site_start_line,
                a.call_site_start_col,
                &a.caller_id,
                &a.callee_name,
            )
                .cmp(&(
                    &b.call_site_file,
                    b.call_site_start_line,
                    b.call_site_start_col,
                    &b.caller_id,
                    &b.callee_name,
                ))
        });
    }

    let mut changed_refs: Vec<impact::ChangedFunctionRef> = Vec::new();
    let mut extra_skipped: Vec<impact::SkippedChanged> = Vec::new();
    let no_crates = crate_roots.is_empty();

    for summary in &files {
        let fd = &summary.file_diff;
        let is_rs_new = fd.new_path.ends_with(".rs");
        let is_rs_old = fd.old_path.ends_with(".rs");
        let is_js_new = !fd.new_path.is_empty() && git::is_js_ts_source_path(&fd.new_path);
        let is_js_old = !fd.old_path.is_empty() && git::is_js_ts_source_path(&fd.old_path);

        // New-side changed functions.
        if !summary.new_changed.is_empty() && (is_rs_new || is_js_new) {
            let refs = impact::build_changed_refs(
                &fd.new_path,
                &summary.new_changed,
                impact::DiffSide::New,
            );
            for r in refs {
                // Only Rust files require a discovered Cargo/Rust crate root.
                if is_rs_new && no_crates {
                    extra_skipped.push(impact::SkippedChanged {
                        fn_name: r.fn_name,
                        file: r.file,
                        side: impact::DiffSide::New,
                        reason: impact::SkippedReason::CrateNotDiscovered,
                        candidates: Vec::new(),
                    });
                } else {
                    changed_refs.push(r);
                }
            }
        }

        // Old-side changed functions (R14 §15.2): never fabricate DiffSide::New
        // references from old-commit line numbers.
        if !summary.old_changed.is_empty() && (is_rs_old || is_js_old) {
            if fd.status == git::DiffStatus::Deleted {
                for f in &summary.old_changed {
                    extra_skipped.push(impact::SkippedChanged {
                        fn_name: f.name.clone(),
                        file: fd.old_path.clone(),
                        side: impact::DiffSide::Old,
                        reason: impact::SkippedReason::FileDeleted,
                        candidates: Vec::new(),
                    });
                }
            } else if is_rs_old && no_crates {
                for f in &summary.old_changed {
                    extra_skipped.push(impact::SkippedChanged {
                        fn_name: f.name.clone(),
                        file: fd.old_path.clone(),
                        side: impact::DiffSide::Old,
                        reason: impact::SkippedReason::CrateNotDiscovered,
                        candidates: Vec::new(),
                    });
                }
            } else {
                changed_refs.extend(impact::build_changed_refs(
                    &fd.old_path,
                    &summary.old_changed,
                    impact::DiffSide::Old,
                ));
            }
        }
    }

    changed_refs.sort_by(|a, b| {
        (&a.file, &a.fn_name, a.start_line, a.end_line, a.side).cmp(&(
            &b.file,
            &b.fn_name,
            b.start_line,
            b.end_line,
            b.side,
        ))
    });
    changed_refs.dedup();

    let match_entries: Vec<(impact::ChangedFunctionRef, impact::MatchResult)> = changed_refs
        .iter()
        .filter(|r| r.side == impact::DiffSide::New)
        .map(|r| (r.clone(), impact::match_changed_ref(&bundle, r)))
        .collect();

    let impact_result = impact::find_impacted(&bundle, &changed_refs);

    let mut all_skipped: Vec<impact::SkippedChanged> = impact_result.skipped_changed.clone();
    all_skipped.extend(extra_skipped);
    all_skipped.sort_by(|a, b| {
        (&a.file, &a.fn_name, a.side, format!("{:?}", a.reason)).cmp(&(
            &b.file,
            &b.fn_name,
            b.side,
            format!("{:?}", b.reason),
        ))
    });
    all_skipped.dedup();

    // Deduplicate module diagnostics deterministically.
    mod_diagnostics.sort_by(|a, b| {
        (&a.declaring_file, &a.declared_name, &a.crate_id).cmp(&(
            &b.declaring_file,
            &b.declared_name,
            &b.crate_id,
        ))
    });
    let mut seen_diags: BTreeSet<(String, String, String)> = BTreeSet::new();
    let module_diagnostics: Vec<graph::ModuleDiagnostic> = mod_diagnostics
        .into_iter()
        .filter(|d| {
            seen_diags.insert((
                d.declaring_file.clone(),
                d.declared_name.clone(),
                d.crate_id.root_file.clone(),
            ))
        })
        .collect();

    let resolution_metrics = ResolutionMetrics::compute_with_external(
        bundle.graph.edge_count(),
        &impact_result.unresolved_calls,
        external_call_count,
    );

    // --- 3. Phase 3: Risk evidence collection & scoring --------------------
    let phase3 = if req.include_risk {
        Some(run_phase3_risk_with_metrics(
            &req.repo_path,
            &req.target_ref,
            &files,
            &rs_files,
            &js_ts_files,
            &match_entries,
            &impact_result,
            &all_skipped,
            &coverage,
            resolution_metrics,
        ))
    } else {
        None
    };

    let mut resolved_edges: Vec<ResolvedEdgeSummary> = bundle
        .graph
        .edge_indices()
        .filter_map(|edge_idx| {
            let (src, dst) = bundle.graph.edge_endpoints(edge_idx)?;
            let edge = bundle.graph.edge_weight(edge_idx)?;
            let caller = bundle.graph.node_weight(src)?;
            let callee = bundle.graph.node_weight(dst)?;
            Some(ResolvedEdgeSummary {
                caller_id: caller.id.clone(),
                callee_id: callee.id.clone(),
                call_site_file: edge.call_site_file.clone(),
                call_site_start_line: edge.call_site_start_line,
                call_site_start_col: edge.call_site_start_col,
                call_site_end_line: edge.call_site_end_line,
                call_site_end_col: edge.call_site_end_col,
                resolution_method: edge.resolution_method.clone(),
            })
        })
        .collect();
    resolved_edges.sort_by(|a, b| {
        (
            &a.caller_id,
            &a.callee_id,
            &a.call_site_file,
            a.call_site_start_line,
            a.call_site_start_col,
            a.call_site_end_line,
            a.call_site_end_col,
        )
            .cmp(&(
                &b.caller_id,
                &b.callee_id,
                &b.call_site_file,
                b.call_site_start_line,
                b.call_site_start_col,
                b.call_site_end_line,
                b.call_site_end_col,
            ))
    });

    let phase2 = Phase2Analysis {
        snapshot_ref: bundle.snapshot_ref,
        crate_root_count: crate_roots.len(),
        node_count: bundle.graph.node_count(),
        edge_count: bundle.graph.edge_count(),
        resolution_metrics,
        resolved_edges,
        ownership_map,
        match_entries,
        impact_result,
        all_skipped,
        module_diagnostics,
    };

    Ok(AnalysisReport {
        repo_path: req.repo_path.clone(),
        base_ref: req.base_ref.clone(),
        target_ref: req.target_ref.clone(),
        any_changed_files: true,
        coverage,
        files,
        total_changed_functions,
        files_with_function_hits,
        phase2: Some(phase2),
        phase3,
    })
}

/// Collect Phase 3 evidence and compute the deterministic [`scorer::RiskAssessment`]
/// with honest language-coverage handling (backwards-compatible wrapper).
#[allow(clippy::too_many_arguments)]
pub fn run_phase3_risk_with_coverage(
    repo_path: &Path,
    target_ref: &str,
    files: &[FileAnalysis],
    rs_files: &[String],
    js_ts_files: &[String],
    match_entries: &[(impact::ChangedFunctionRef, impact::MatchResult)],
    impact_result: &impact::ImpactResult,
    all_skipped: &[impact::SkippedChanged],
    coverage: &AnalysisCoverage,
    resolved_edge_count: usize,
) -> Phase3Analysis {
    let resolution_metrics =
        ResolutionMetrics::compute(resolved_edge_count, &impact_result.unresolved_calls);
    run_phase3_risk_with_metrics(
        repo_path,
        target_ref,
        files,
        rs_files,
        js_ts_files,
        match_entries,
        impact_result,
        all_skipped,
        coverage,
        resolution_metrics,
    )
}

/// Collect Phase 3 evidence using exact [`ResolutionMetrics`] (separating external,
/// unsupported, ambiguous, and internal unresolved calls).
#[allow(clippy::too_many_arguments)]
pub fn run_phase3_risk_with_metrics(
    repo_path: &Path,
    target_ref: &str,
    files: &[FileAnalysis],
    rs_files: &[String],
    js_ts_files: &[String],
    match_entries: &[(impact::ChangedFunctionRef, impact::MatchResult)],
    impact_result: &impact::ImpactResult,
    all_skipped: &[impact::SkippedChanged],
    coverage: &AnalysisCoverage,
    resolution_metrics: ResolutionMetrics,
) -> Phase3Analysis {
    // When files changed but zero matched a supported static analyzer, never
    // report Low risk or zero fan-out/depth as measured evidence.
    if coverage.analysis_status == AnalysisStatus::NoSupportedFiles {
        let signals = scorer::ScoringSignals {
            fan_out: None,
            depth: None,
            churn: None,
            test_protection: None,
            summary_facts: scorer::RiskSummaryFacts {
                matched_changed_function_count: 0,
                changed_file_count: 0,
                unique_impacted_function_count: 0,
                max_impact_depth: 0,
                unresolved_call_count: impact_result.unresolved_calls.len(),
                skipped_change_count: all_skipped.len(),
            },
        };
        let assessment = scorer::score_from_signals(&signals);
        let hv = build_historical_validation_report(repo_path, target_ref);
        let intelligence = scorer::assess_risk_intelligence(
            &scorer::RiskIntelligenceInput {
                has_any_changes: true,
                total_changed_files: coverage.total_changed_files,
                analyzed_changed_files: 0,
                unsupported_changed_files: coverage.unsupported_file_count,
                is_partial_coverage: false,
                no_supported_files: true,
                changed_files_with_syntax_errors: 0,
                total_files_with_syntax_errors: 0,
                impact_available: false,
                direct_impacted_count: 0,
                indirect_impacted_count: 0,
                unique_impacted_count: 0,
                max_impact_depth: 0,
                important_path_count: 0,
                added_function_count: 0,
                modified_function_count: 0,
                deleted_function_count: 0,
                changed_lines_added: 0,
                changed_lines_deleted: 0,
                matched_changed_function_count: 0,
                skipped_change_count: all_skipped.len(),
                max_file_churn_90d: None,
                churn_complete: false,
                public_api_change_count: None,
                test_signal_available: false,
                repo_has_tests: false,
                has_inline_tests: false,
                associated_test_file_count: 0,
                changed_test_file_count: 0,
                unrelated_changed_test_file_count: 0,
                per_file_test_protection: None,
                resolved_edge_count: resolution_metrics.resolved_call_sites,
                unresolved_call_count: impact_result.unresolved_calls.len(),
                ambiguous_call_count: resolution_metrics.ambiguous_call_sites,
                unsupported_call_count: resolution_metrics.unsupported_call_sites,
                external_call_count: resolution_metrics.external_call_sites,
                internal_unresolved_call_count: resolution_metrics.internal_unresolved_call_sites,
                historical_validation: Some(hv),
            },
            scorer::RiskWeights::default(),
        );
        let collection_caveats = vec![format!(
            "No supported source files were analyzed: all {} changed file(s) use unsupported languages/file types. Impact, churn, and test-protection signals are marked Unavailable rather than zero.",
            coverage.unsupported_file_count
        )];
        return Phase3Analysis {
            assessment,
            intelligence: Some(intelligence),
            collection_caveats,
        };
    }

    let target_files: BTreeSet<String> = files
        .iter()
        .filter(|s| s.file_diff.status != git::DiffStatus::Deleted)
        .filter(|s| {
            s.file_diff.new_path.ends_with(".rs")
                || git::is_js_ts_source_path(&s.file_diff.new_path)
        })
        .map(|s| s.file_diff.new_path.clone())
        .collect();

    let mut matched_ids: BTreeSet<parser::SymbolId> = BTreeSet::new();
    let mut changed_fn_names: BTreeSet<String> = BTreeSet::new();
    for (cref, m) in match_entries {
        match m {
            impact::MatchResult::Confirmed(id) | impact::MatchResult::Probable(id) => {
                matched_ids.insert(id.clone());
                changed_fn_names.insert(cref.fn_name.clone());
            }
            impact::MatchResult::Ambiguous(_) | impact::MatchResult::NotFound => {}
        }
    }

    let mut collection_caveats: Vec<String> = Vec::new();
    if coverage.analysis_status == AnalysisStatus::Partial {
        collection_caveats.push(format!(
            "Partial language coverage: {} of {} changed file(s) were analyzed; {} file(s) use unsupported languages/file types and were excluded from impact and risk calculations.",
            coverage.analyzed_file_count,
            coverage.total_changed_files,
            coverage.unsupported_file_count
        ));
    }

    let impact_unavailable = matched_ids.is_empty() && !all_skipped.is_empty();
    let (fan_out, depth) = if impact_unavailable {
        let has_discovery_skip = all_skipped.iter().any(|s| {
            matches!(
                s.reason,
                impact::SkippedReason::CrateNotDiscovered
                    | impact::SkippedReason::ModuleOwnershipUnverified
            )
        });
        let msg = if has_discovery_skip {
            "Impact evidence (fan-out and depth) is unavailable because no changed functions were matched and crate/graph discovery skipped the relevant changes."
        } else {
            "Impact evidence (fan-out and depth) is unavailable because no changed functions were matched and all changed items were skipped."
        };
        collection_caveats.push(msg.to_string());
        (None, None)
    } else {
        (
            Some(collect_fan_out_signal(impact_result)),
            Some(collect_depth_signal(impact_result)),
        )
    };

    let (churn, churn_note) = collect_churn_signal(repo_path, target_ref, &target_files);
    if let Some(note) = churn_note {
        collection_caveats.push(note);
    }

    let (test_protection, test_note) = collect_test_protection_signal_multilang(
        repo_path,
        target_ref,
        rs_files,
        js_ts_files,
        &target_files,
        &changed_fn_names,
    );
    if let Some(note) = test_note {
        collection_caveats.push(note);
    }

    let unique_impacted_function_count = fan_out.as_ref().map_or(0, |f| f.unique_impacted_count);
    let max_impact_depth = depth.as_ref().map_or(0, |d| d.max_impact_depth);

    let mut added_fn_count = 0usize;
    let mut modified_fn_count = 0usize;
    let mut deleted_fn_count = 0usize;
    let mut changed_lines_added = 0usize;
    let mut changed_lines_deleted = 0usize;
    let mut changed_test_paths: BTreeSet<String> = BTreeSet::new();
    for fa in files {
        let p = if !fa.file_diff.new_path.is_empty() {
            &fa.file_diff.new_path
        } else {
            &fa.file_diff.old_path
        };
        if git::is_js_ts_test_path(p) || p.split('/').any(|seg| seg == "tests") {
            changed_test_paths.insert(p.clone());
        }
        for r in &fa.file_diff.new_ranges {
            if r.end >= r.start {
                changed_lines_added =
                    changed_lines_added.saturating_add((r.end - r.start + 1) as usize);
            }
        }
        for r in &fa.file_diff.old_ranges {
            if r.end >= r.start {
                changed_lines_deleted =
                    changed_lines_deleted.saturating_add((r.end - r.start + 1) as usize);
            }
        }
        for cf in &fa.classified_functions {
            match cf.kind {
                FunctionChangeKind::Added => added_fn_count += 1,
                FunctionChangeKind::Modified => modified_fn_count += 1,
                FunctionChangeKind::Deleted => deleted_fn_count += 1,
            }
        }
    }

    let (max_file_churn_90d, churn_complete) = match churn.as_ref() {
        Some(c) => (
            c.files.iter().map(|f| f.distinct_commit_count).max(),
            c.status == git::ChurnStatus::Complete && !c.truncated,
        ),
        None => (None, false),
    };

    let (
        test_avail,
        repo_has_tests,
        has_inline_tests,
        assoc_test_count,
        associated_changed_test_file_count,
        unrelated_changed_test_file_count,
    ) = match test_protection.as_ref() {
        Some(t) => {
            let assoc_set: BTreeSet<&str> = t
                .associated_integration_test_files
                .iter()
                .map(String::as_str)
                .collect();
            let assoc_changed = changed_test_paths
                .iter()
                .filter(|p| assoc_set.contains(p.as_str()))
                .count();
            let unrel_changed = changed_test_paths.len().saturating_sub(assoc_changed);
            (
                true,
                t.repo_has_tests,
                t.has_inline_tests,
                t.associated_integration_test_files.len(),
                assoc_changed,
                unrel_changed,
            )
        }
        None => (false, false, false, 0, 0, changed_test_paths.len()),
    };

    // Deduplicate parse/syntax error diagnostics by unique file path so one
    // malformed file is never counted multiple times. Strictly exclude warnings
    // and unsupported-language notices.
    let mut syntax_error_files: BTreeSet<String> = BTreeSet::new();
    for d in &coverage.diagnostics {
        if matches!(
            d.category.as_str(),
            "SyntaxError" | "ParseError" | "UnreadableFile"
        ) {
            syntax_error_files.insert(d.file.clone());
        }
    }
    let total_files_with_syntax_errors = syntax_error_files.len();
    let changed_files_with_syntax_errors = target_files
        .iter()
        .filter(|f| syntax_error_files.contains(*f))
        .count();

    // Per-file aggregated test protection for Risk Intelligence v2.
    let per_file_test_protection = if let Some(ref tp) = test_protection {
        collect_per_file_test_protection(
            repo_path,
            target_ref,
            files,
            &target_files,
            &changed_test_paths,
            tp.repo_has_tests,
        )
    } else {
        None
    };

    let hv = build_historical_validation_report(repo_path, target_ref);
    let intelligence = scorer::assess_risk_intelligence(
        &scorer::RiskIntelligenceInput {
            has_any_changes: coverage.total_changed_files > 0,
            total_changed_files: coverage.total_changed_files,
            analyzed_changed_files: coverage.analyzed_file_count,
            unsupported_changed_files: coverage.unsupported_file_count,
            is_partial_coverage: coverage.analysis_status == AnalysisStatus::Partial,
            no_supported_files: coverage.analysis_status == AnalysisStatus::NoSupportedFiles,
            changed_files_with_syntax_errors,
            total_files_with_syntax_errors,
            impact_available: !impact_unavailable,
            direct_impacted_count: fan_out.as_ref().map_or(0, |f| f.direct_impacted_count),
            indirect_impacted_count: fan_out.as_ref().map_or(0, |f| f.indirect_impacted_count),
            unique_impacted_count: unique_impacted_function_count,
            max_impact_depth,
            important_path_count: impact_result.impacted.len(),
            added_function_count: added_fn_count,
            modified_function_count: modified_fn_count,
            deleted_function_count: deleted_fn_count,
            changed_lines_added,
            changed_lines_deleted,
            matched_changed_function_count: matched_ids.len(),
            skipped_change_count: all_skipped.len(),
            max_file_churn_90d,
            churn_complete,
            public_api_change_count: None,
            test_signal_available: test_avail,
            repo_has_tests,
            has_inline_tests,
            associated_test_file_count: assoc_test_count,
            changed_test_file_count: associated_changed_test_file_count,
            unrelated_changed_test_file_count,
            per_file_test_protection,
            resolved_edge_count: resolution_metrics.resolved_call_sites,
            unresolved_call_count: impact_result.unresolved_calls.len(),
            ambiguous_call_count: resolution_metrics.ambiguous_call_sites,
            unsupported_call_count: resolution_metrics.unsupported_call_sites,
            external_call_count: resolution_metrics.external_call_sites,
            internal_unresolved_call_count: resolution_metrics.internal_unresolved_call_sites,
            historical_validation: Some(hv),
        },
        scorer::RiskWeights::default(),
    );

    let signals = scorer::ScoringSignals {
        fan_out,
        depth,
        churn,
        test_protection,
        summary_facts: scorer::RiskSummaryFacts {
            matched_changed_function_count: matched_ids.len(),
            changed_file_count: target_files.len(),
            unique_impacted_function_count,
            max_impact_depth,
            unresolved_call_count: impact_result.unresolved_calls.len(),
            skipped_change_count: all_skipped.len(),
        },
    };

    let assessment = scorer::score_from_signals(&signals);
    Phase3Analysis {
        assessment,
        intelligence: Some(intelligence),
        collection_caveats,
    }
}

fn build_historical_validation_report(
    repo_path: &Path,
    target_ref: &str,
) -> scorer::HistoricalValidationReport {
    match git::scan_historical_validation_signals(repo_path, target_ref, 200) {
        Ok(scan) => scorer::HistoricalValidationReport {
            feasible: false,
            commits_inspected: scan.commits_inspected,
            fix_keyword_commits: scan.fix_keyword_commits,
            revert_commits: scan.revert_commits,
            truncated: scan.truncated,
            summary: format!(
                "Inspected {} first-parent commit(s) ({} fix-keyword, {} revert). Historical validation is not yet feasible reliably because commit messages alone cannot prove which earlier change caused a later fix; this data is excluded from the risk score.",
                scan.commits_inspected, scan.fix_keyword_commits, scan.revert_commits
            ),
        },
        Err(e) => scorer::HistoricalValidationReport {
            feasible: false,
            commits_inspected: 0,
            fix_keyword_commits: 0,
            revert_commits: 0,
            truncated: false,
            summary: format!(
                "Historical validation metadata could not be collected ({e:#}); excluded from risk score."
            ),
        },
    }
}

fn is_test_source_path(path: &str) -> bool {
    git::is_js_ts_test_path(path) || path.split('/').any(|seg| seg == "tests")
}

/// Evaluate static test protection independently for each changed production
/// (non-test) source file and aggregate using half-up integer mean.
///
/// Prevents a handful of matching changed test files from awarding maximum test
/// protection to an entire large multi-file diff.
fn collect_per_file_test_protection(
    repo_path: &Path,
    target_ref: &str,
    files: &[FileAnalysis],
    target_files: &BTreeSet<String>,
    changed_test_paths: &BTreeSet<String>,
    repo_has_tests: bool,
) -> Option<scorer::PerFileTestProtection> {
    let prod_files: Vec<String> = target_files
        .iter()
        .filter(|p| !is_test_source_path(p))
        .cloned()
        .collect();

    if prod_files.is_empty() {
        return Some(scorer::PerFileTestProtection {
            total_production_files: 0,
            files_with_assoc_tests_changed: 0,
            files_with_static_tests_only: 0,
            files_without_detected_tests: 0,
            aggregated_risk_score: 0,
            repo_has_tests,
        });
    }

    if !repo_has_tests {
        return Some(scorer::PerFileTestProtection {
            total_production_files: prod_files.len(),
            files_with_assoc_tests_changed: 0,
            files_with_static_tests_only: 0,
            files_without_detected_tests: prod_files.len(),
            aggregated_risk_score: 100,
            repo_has_tests: false,
        });
    }

    // Index changed function names per target file.
    let mut fns_by_file: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for fa in files {
        if !fa.file_diff.new_path.is_empty() {
            let entry = fns_by_file
                .entry(fa.file_diff.new_path.as_str())
                .or_default();
            for cf in &fa.classified_functions {
                entry.insert(cf.name.as_str());
            }
        }
    }

    // Load identifier sets once per test file (deterministic BTreeMap).
    let rs_test_files = git::list_test_rs_files(repo_path, target_ref).unwrap_or_default();
    let js_test_files = git::list_js_ts_test_files(repo_path, target_ref).unwrap_or_default();
    let mut test_idents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for tf in rs_test_files.into_iter().chain(js_test_files.into_iter()) {
        if let Ok(src) = git::read_blob(repo_path, target_ref, &tf) {
            test_idents.insert(tf, extract_code_identifiers(&src));
        }
    }

    let mut total_score: u64 = 0;
    let mut files_with_assoc_tests_changed = 0usize;
    let mut files_with_static_tests_only = 0usize;
    let mut files_without_detected_tests = 0usize;

    for file in &prod_files {
        let is_rs = file.ends_with(".rs");
        let has_inline = if is_rs {
            git::read_blob(repo_path, target_ref, file)
                .ok()
                .and_then(|src| parser::find_test_items(&src).ok())
                .is_some_and(|info| info.has_inline_tests)
        } else {
            false
        };

        // Per-file matching tokens: exclude generic stems/function names.
        let mut tokens: BTreeSet<String> = BTreeSet::new();
        if let Some(stem) = Path::new(file).file_stem().and_then(|s| s.to_str())
            && !matches!(
                stem,
                "lib" | "main" | "mod" | "index" | "app" | "utils" | "types" | "config"
            )
        {
            tokens.insert(stem.to_string());
        }
        if let Some(fns) = fns_by_file.get(file.as_str()) {
            for name in fns {
                if !matches!(
                    *name,
                    "main"
                        | "new"
                        | "default"
                        | "from"
                        | "into"
                        | "fmt"
                        | "constructor"
                        | "render"
                        | "setup"
                        | "run"
                        | "init"
                ) {
                    tokens.insert((*name).to_string());
                }
            }
        }

        let mut has_assoc = false;
        let mut assoc_changed = false;
        if !tokens.is_empty() {
            for (tf, idents) in &test_idents {
                // Only associate Rust tests with Rust files and JS/TS tests with JS/TS files.
                let tf_is_rs = tf.ends_with(".rs");
                if tf_is_rs != is_rs {
                    continue;
                }
                if tokens.iter().any(|tok| idents.contains(tok)) {
                    has_assoc = true;
                    if changed_test_paths.contains(tf) {
                        assoc_changed = true;
                        break;
                    }
                }
            }
        }

        let file_score: u8 = if assoc_changed && has_assoc && has_inline {
            files_with_assoc_tests_changed += 1;
            10
        } else if assoc_changed && (has_assoc || has_inline) {
            files_with_assoc_tests_changed += 1;
            20
        } else if has_inline && has_assoc {
            files_with_static_tests_only += 1;
            40
        } else if has_inline || has_assoc {
            files_with_static_tests_only += 1;
            60
        } else {
            files_without_detected_tests += 1;
            80
        };
        total_score += u64::from(file_score);
    }

    let n = prod_files.len() as u64;
    let avg = ((total_score + n / 2) / n).min(100) as u8;

    Some(scorer::PerFileTestProtection {
        total_production_files: prod_files.len(),
        files_with_assoc_tests_changed,
        files_with_static_tests_only,
        files_without_detected_tests,
        aggregated_risk_score: avg,
        repo_has_tests: true,
    })
}

fn collect_test_protection_signal_multilang(
    repo_path: &Path,
    target_ref: &str,
    rs_files: &[String],
    _js_ts_files: &[String],
    target_files: &BTreeSet<String>,
    changed_fn_names: &BTreeSet<String>,
) -> (Option<scorer::TestProtectionSignal>, Option<String>) {
    let rs_targets: BTreeSet<String> = target_files
        .iter()
        .filter(|p| p.ends_with(".rs"))
        .cloned()
        .collect();
    let js_targets: BTreeSet<String> = target_files
        .iter()
        .filter(|p| git::is_js_ts_source_path(p))
        .cloned()
        .collect();

    if js_targets.is_empty() {
        return collect_test_protection_signal(
            repo_path,
            target_ref,
            rs_files,
            &rs_targets,
            changed_fn_names,
        );
    }

    let mut has_inline_tests = false;
    let mut repo_has_tests = false;
    let mut associated_files: BTreeSet<String> = BTreeSet::new();

    if !rs_targets.is_empty() {
        let (rs_sig, rs_note) = collect_test_protection_signal(
            repo_path,
            target_ref,
            rs_files,
            &rs_targets,
            changed_fn_names,
        );
        if let Some(sig) = rs_sig {
            has_inline_tests |= sig.has_inline_tests;
            repo_has_tests |= sig.repo_has_tests;
            associated_files.extend(sig.associated_integration_test_files);
        } else {
            return (None, rs_note);
        }
    }

    let js_test_files = match git::list_js_ts_test_files(repo_path, target_ref) {
        Ok(f) => f,
        Err(e) => {
            return (
                None,
                Some(format!(
                    "JS/TS test file enumeration failed and was marked Unavailable: {e:#}"
                )),
            );
        }
    };
    if !js_test_files.is_empty() {
        repo_has_tests = true;
    }

    let mut target_tokens: BTreeSet<String> = BTreeSet::new();
    for file in &js_targets {
        if let Some(stem) = Path::new(file).file_stem().and_then(|s| s.to_str())
            && !matches!(stem, "index" | "main" | "app")
        {
            target_tokens.insert(stem.to_string());
        }
    }
    for name in changed_fn_names {
        if !matches!(name.as_str(), "default" | "constructor" | "render") {
            target_tokens.insert(name.clone());
        }
    }

    if !target_tokens.is_empty() {
        for test_file in &js_test_files {
            if let Ok(src) = git::read_blob(repo_path, target_ref, test_file) {
                let idents = extract_code_identifiers(&src);
                if target_tokens.iter().any(|tok| idents.contains(tok)) {
                    associated_files.insert(test_file.clone());
                }
            }
        }
    }

    (
        Some(scorer::TestProtectionSignal {
            has_inline_tests,
            associated_integration_test_files: associated_files.into_iter().collect(),
            repo_has_tests,
        }),
        None,
    )
}

/// Collect Phase 3 evidence and compute the deterministic [`scorer::RiskAssessment`].
pub fn run_phase3_risk(
    repo_path: &Path,
    target_ref: &str,
    files: &[FileAnalysis],
    rs_files: &[String],
    match_entries: &[(impact::ChangedFunctionRef, impact::MatchResult)],
    impact_result: &impact::ImpactResult,
    all_skipped: &[impact::SkippedChanged],
) -> Phase3Analysis {
    let target_files: BTreeSet<String> = files
        .iter()
        .filter(|s| s.file_diff.status != git::DiffStatus::Deleted)
        .filter(|s| s.file_diff.new_path.ends_with(".rs"))
        .map(|s| s.file_diff.new_path.clone())
        .collect();

    let mut matched_ids: BTreeSet<parser::SymbolId> = BTreeSet::new();
    let mut changed_fn_names: BTreeSet<String> = BTreeSet::new();
    for (cref, m) in match_entries {
        match m {
            impact::MatchResult::Confirmed(id) | impact::MatchResult::Probable(id) => {
                matched_ids.insert(id.clone());
                changed_fn_names.insert(cref.fn_name.clone());
            }
            impact::MatchResult::Ambiguous(_) | impact::MatchResult::NotFound => {}
        }
    }

    let mut collection_caveats: Vec<String> = Vec::new();
    let impact_unavailable = matched_ids.is_empty() && !all_skipped.is_empty();

    let (fan_out, depth) = if impact_unavailable {
        let has_discovery_skip = all_skipped.iter().any(|s| {
            matches!(
                s.reason,
                impact::SkippedReason::CrateNotDiscovered
                    | impact::SkippedReason::ModuleOwnershipUnverified
            )
        });
        let msg = if has_discovery_skip {
            "Impact evidence (fan-out and depth) is unavailable because no changed functions were matched and crate/graph discovery skipped the relevant changes."
        } else {
            "Impact evidence (fan-out and depth) is unavailable because no changed functions were matched and all changed items were skipped."
        };
        collection_caveats.push(msg.to_string());
        (None, None)
    } else {
        (
            Some(collect_fan_out_signal(impact_result)),
            Some(collect_depth_signal(impact_result)),
        )
    };

    let (churn, churn_note) = collect_churn_signal(repo_path, target_ref, &target_files);
    if let Some(note) = churn_note {
        collection_caveats.push(note);
    }

    let (test_protection, test_note) = collect_test_protection_signal(
        repo_path,
        target_ref,
        rs_files,
        &target_files,
        &changed_fn_names,
    );
    if let Some(note) = test_note {
        collection_caveats.push(note);
    }

    let unique_impacted_function_count = fan_out.as_ref().map_or(0, |f| f.unique_impacted_count);
    let max_impact_depth = depth.as_ref().map_or(0, |d| d.max_impact_depth);

    let signals = scorer::ScoringSignals {
        fan_out,
        depth,
        churn,
        test_protection,
        summary_facts: scorer::RiskSummaryFacts {
            matched_changed_function_count: matched_ids.len(),
            changed_file_count: target_files.len(),
            unique_impacted_function_count,
            max_impact_depth,
            unresolved_call_count: impact_result.unresolved_calls.len(),
            skipped_change_count: all_skipped.len(),
        },
    };

    let assessment = scorer::score_from_signals(&signals);
    Phase3Analysis {
        assessment,
        intelligence: None,
        collection_caveats,
    }
}

/// Deduplicate impacted functions by `SymbolId` and split into direct (1 hop)
/// vs indirect (> 1 hop) counts without counting parallel edges multiple times.
pub fn collect_fan_out_signal(impact_result: &impact::ImpactResult) -> scorer::FanOutSignal {
    let mut by_id: BTreeMap<&parser::SymbolId, usize> = BTreeMap::new();
    for imp in &impact_result.impacted {
        let len = imp.path_to_changed.len();
        by_id
            .entry(&imp.id)
            .and_modify(|existing| {
                if len < *existing {
                    *existing = len;
                }
            })
            .or_insert(len);
    }

    let unique_impacted_count = by_id.len();
    let direct_impacted_count = by_id.values().filter(|&&d| d == 1).count();
    let indirect_impacted_count = by_id.values().filter(|&&d| d > 1).count();

    scorer::FanOutSignal {
        unique_impacted_count,
        direct_impacted_count,
        indirect_impacted_count,
    }
}

/// Derive maximum shortest-path depth and a deterministic witness (smallest
/// `SymbolId` among callers achieving that depth) directly from `ImpactResult`.
pub fn collect_depth_signal(impact_result: &impact::ImpactResult) -> scorer::DepthSignal {
    let witness = impact_result.impacted.iter().max_by(|a, b| {
        a.path_to_changed
            .len()
            .cmp(&b.path_to_changed.len())
            .then_with(|| b.id.cmp(&a.id))
    });

    match witness {
        None => scorer::DepthSignal {
            max_impact_depth: 0,
            witness_caller: None,
            witness_path: Vec::new(),
        },
        Some(imp) => scorer::DepthSignal {
            max_impact_depth: imp.path_to_changed.len(),
            witness_caller: Some(imp.id.clone()),
            witness_path: imp.path_to_changed.clone(),
        },
    }
}

/// Collect deterministic file-level churn from committed Git history without
/// failing Phase 1/2 if history inspection errors.
pub fn collect_churn_signal(
    repo_path: &Path,
    target_ref: &str,
    target_files: &BTreeSet<String>,
) -> (Option<scorer::ChurnSignal>, Option<String>) {
    if target_files.is_empty() {
        return (None, None);
    }

    let files_vec: Vec<String> = target_files.iter().cloned().collect();
    match git::compute_file_churn(
        repo_path,
        target_ref,
        &files_vec,
        git::DEFAULT_CHURN_WINDOW_DAYS,
        git::DEFAULT_CHURN_MAX_COMMITS,
    ) {
        Ok(report) => match report.file_commit_counts {
            Some(counts) => {
                let files: Vec<scorer::FileChurnEntry> = counts
                    .into_iter()
                    .map(|(file, distinct_commit_count)| scorer::FileChurnEntry {
                        file,
                        distinct_commit_count,
                    })
                    .collect();
                (
                    Some(scorer::ChurnSignal {
                        files,
                        window_days: report.window_days,
                        commits_inspected: report.commits_inspected,
                        truncated: report.truncated_by_limit,
                        status: report.status,
                    }),
                    None,
                )
            }
            None => (
                None,
                Some(format!(
                    "Code churn counts unavailable (status: {:?}, commits inspected: {}, truncated: {}).",
                    report.status, report.commits_inspected, report.truncated_by_limit
                )),
            ),
        },
        Err(e) => (
            None,
            Some(format!(
                "Code churn collection failed and was marked Unavailable: {e:#}"
            )),
        ),
    }
}

/// Collect read-only static test-presence evidence from committed blobs without
/// inserting test files into the Phase 2 dependency graph.
pub fn collect_test_protection_signal(
    repo_path: &Path,
    target_ref: &str,
    rs_files: &[String],
    target_files: &BTreeSet<String>,
    changed_fn_names: &BTreeSet<String>,
) -> (Option<scorer::TestProtectionSignal>, Option<String>) {
    if target_files.is_empty() {
        return (None, None);
    }

    let test_files = match git::list_test_rs_files(repo_path, target_ref) {
        Ok(files) => files,
        Err(e) => {
            return (
                None,
                Some(format!(
                    "Test file enumeration failed and was marked Unavailable: {e:#}"
                )),
            );
        }
    };

    let mut has_inline_tests = false;
    for file in target_files {
        let src = match git::read_blob(repo_path, target_ref, file) {
            Ok(s) => s,
            Err(e) => {
                return (
                    None,
                    Some(format!(
                        "Could not read '{file}' for inline test discovery: {e:#}"
                    )),
                );
            }
        };
        let info = match parser::find_test_items(&src) {
            Ok(i) => i,
            Err(e) => {
                return (
                    None,
                    Some(format!(
                        "Could not inspect AST test items in '{file}': {e:#}"
                    )),
                );
            }
        };
        if info.has_inline_tests {
            has_inline_tests = true;
        }
    }

    let mut repo_has_tests = !test_files.is_empty() || has_inline_tests;
    if !repo_has_tests {
        for file in rs_files {
            if target_files.contains(file) {
                continue;
            }
            let src = match git::read_blob(repo_path, target_ref, file) {
                Ok(s) => s,
                Err(e) => {
                    return (
                        None,
                        Some(format!(
                            "Could not read '{file}' while checking repository test presence: {e:#}"
                        )),
                    );
                }
            };
            let info = match parser::find_test_items(&src) {
                Ok(i) => i,
                Err(e) => {
                    return (
                        None,
                        Some(format!(
                            "Could not inspect AST test items in '{file}': {e:#}"
                        )),
                    );
                }
            };
            if info.has_inline_tests {
                repo_has_tests = true;
                break;
            }
        }
    }

    let mut target_tokens: BTreeSet<String> = BTreeSet::new();
    for file in target_files {
        if let Some(stem) = Path::new(file).file_stem().and_then(|s| s.to_str())
            && !matches!(stem, "lib" | "main" | "mod")
        {
            target_tokens.insert(stem.to_string());
        }
    }
    for fn_name in changed_fn_names {
        if !matches!(
            fn_name.as_str(),
            "main" | "new" | "default" | "from" | "into" | "fmt"
        ) {
            target_tokens.insert(fn_name.clone());
        }
    }

    let mut associated_integration_test_files: Vec<String> = Vec::new();
    if !target_tokens.is_empty() {
        for test_file in &test_files {
            let src = match git::read_blob(repo_path, target_ref, test_file) {
                Ok(s) => s,
                Err(e) => {
                    return (
                        None,
                        Some(format!(
                            "Could not read integration test file '{test_file}': {e:#}"
                        )),
                    );
                }
            };
            let idents = extract_code_identifiers(&src);
            if target_tokens.iter().any(|tok| idents.contains(tok)) {
                associated_integration_test_files.push(test_file.clone());
            }
        }
    }
    associated_integration_test_files.sort();
    associated_integration_test_files.dedup();

    (
        Some(scorer::TestProtectionSignal {
            has_inline_tests,
            associated_integration_test_files,
            repo_has_tests,
        }),
        None,
    )
}

/// Format a [`parser::SymbolId`] deterministically for CLI and API display.
pub fn format_symbol(id: &parser::SymbolId) -> String {
    let mod_prefix = if id.mod_path.is_empty() {
        String::new()
    } else {
        format!("{}::", id.mod_path.join("::"))
    };

    let item = match &id.impl_context {
        parser::ImplContext::Free => format!("{mod_prefix}{}", id.fn_name),
        parser::ImplContext::Inherent(ty) => format!("{mod_prefix}{ty}::{}", id.fn_name),
        parser::ImplContext::TraitImpl {
            trait_repr,
            type_repr,
        } => format!("{mod_prefix}<{type_repr} as {trait_repr}>::{}", id.fn_name),
    };

    let tag = if id.crate_id.is_unowned_sentinel() {
        " [unowned]"
    } else if id.crate_id.confidence == parser::CrateConfidence::Heuristic {
        " [heuristic]"
    } else {
        ""
    };

    format!("{}::{item}{tag}", id.file)
}

/// Extract Rust code identifier tokens while skipping line comments, block
/// comments, standard string literals, and raw string literals.
fn extract_code_identifiers(source: &str) -> BTreeSet<String> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut tokens = BTreeSet::new();

    while i < len {
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if bytes[i] == b'r' && i + 1 < len && (bytes[i + 1] == b'"' || bytes[i + 1] == b'#') {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < len && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < len && bytes[j] == b'"' {
                j += 1;
                while j < len {
                    if bytes[j] == b'"' {
                        let mut k = 0usize;
                        while k < hashes && j + 1 + k < len && bytes[j + 1 + k] == b'#' {
                            k += 1;
                        }
                        if k == hashes {
                            j += 1 + hashes;
                            break;
                        }
                    }
                    j += 1;
                }
                i = j;
                continue;
            }
        }
        if bytes[i] == b'"' {
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if let Ok(tok) = std::str::from_utf8(&bytes[start..i]) {
                tokens.insert(tok.to_string());
            }
            continue;
        }
        i += 1;
    }

    tokens
}
