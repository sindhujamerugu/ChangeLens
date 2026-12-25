//! Shared, deterministic ChangeLens analysis pipeline (Phases 1–3).
//!
//! Reused identically by both the CLI binary (`src/main.rs`) and the Axum
//! REST API (`src/api.rs`). Performs zero formatting and zero network I/O.

use crate::{diff, git, graph, impact, parser, scorer};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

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

/// Complete Phase 2 graph + impact result bundle.
#[derive(Debug)]
pub struct Phase2Analysis {
    pub snapshot_ref: String,
    pub crate_root_count: usize,
    pub node_count: usize,
    pub edge_count: usize,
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
    pub collection_caveats: Vec<String>,
}

/// Structured output of a single [`analyze`] call.
#[derive(Debug)]
pub struct AnalysisReport {
    pub repo_path: PathBuf,
    pub base_ref: String,
    pub target_ref: String,
    pub any_changed_files: bool,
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
            files: Vec::new(),
            total_changed_functions: 0,
            files_with_function_hits: 0,
            phase2: None,
            phase3: None,
        });
    }

    let mut files: Vec<FileAnalysis> = Vec::new();
    let mut total_changed_functions: usize = 0;
    let mut files_with_function_hits: usize = 0;

    for file_diff in file_diffs {
        let is_rust_new = file_diff.new_path.ends_with(".rs");
        let is_rust_old = file_diff.old_path.ends_with(".rs");
        if !is_rust_new && !is_rust_old {
            continue;
        }

        let mut old_changed: Vec<diff::ChangedFunction> = Vec::new();
        let mut new_changed: Vec<diff::ChangedFunction> = Vec::new();
        let mut old_hits: BTreeSet<String> = BTreeSet::new();
        let mut new_hits: BTreeSet<String> = BTreeSet::new();
        let mut warnings: Vec<String> = Vec::new();

        if !file_diff.old_ranges.is_empty() && is_rust_old {
            match git::read_blob(&req.repo_path, &req.base_ref, &file_diff.old_path) {
                Ok(source) => match parser::extract_functions(&source) {
                    Ok(functions) => {
                        old_changed =
                            diff::find_changed_functions(&functions, &file_diff.old_ranges);
                        for f in &old_changed {
                            old_hits.insert(f.name.clone());
                        }
                    }
                    Err(e) => warnings.push(format!("Could not parse old version: {e}")),
                },
                Err(e) => warnings.push(format!("Could not read old blob: {e}")),
            }
        }

        if !file_diff.new_ranges.is_empty() && is_rust_new {
            match git::read_blob(&req.repo_path, &req.target_ref, &file_diff.new_path) {
                Ok(source) => match parser::extract_functions(&source) {
                    Ok(functions) => {
                        new_changed =
                            diff::find_changed_functions(&functions, &file_diff.new_ranges);
                        for f in &new_changed {
                            new_hits.insert(f.name.clone());
                        }
                    }
                    Err(e) => warnings.push(format!("Could not parse new version: {e}")),
                },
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

    if !req.include_graph {
        return Ok(AnalysisReport {
            repo_path: req.repo_path.clone(),
            base_ref: req.base_ref.clone(),
            target_ref: req.target_ref.clone(),
            any_changed_files: true,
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
    let crate_roots = graph::discover_crate_roots(&rs_files);
    let (ownership_map, mut mod_diagnostics) =
        graph::resolve_module_ownership(&req.repo_path, &req.target_ref, &rs_files, &crate_roots)
            .map_err(classify_git_error)?;
    let bundle = graph::build_graph(&req.repo_path, &req.target_ref).map_err(classify_git_error)?;

    let mut changed_refs: Vec<impact::ChangedFunctionRef> = Vec::new();
    let mut extra_skipped: Vec<impact::SkippedChanged> = Vec::new();
    let no_crates = crate_roots.is_empty();

    for summary in &files {
        let fd = &summary.file_diff;

        // New-side changed functions.
        if !summary.new_changed.is_empty() && fd.new_path.ends_with(".rs") {
            let refs = impact::build_changed_refs(
                &fd.new_path,
                &summary.new_changed,
                impact::DiffSide::New,
            );
            for r in refs {
                if no_crates {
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
        if !summary.old_changed.is_empty() && fd.old_path.ends_with(".rs") {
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
            } else if no_crates {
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

    // --- 3. Phase 3: Risk evidence collection & scoring --------------------
    let phase3 = if req.include_risk {
        Some(run_phase3_risk(
            &req.repo_path,
            &req.target_ref,
            &files,
            &rs_files,
            &match_entries,
            &impact_result,
            &all_skipped,
        ))
    } else {
        None
    };

    let phase2 = Phase2Analysis {
        snapshot_ref: bundle.snapshot_ref,
        crate_root_count: crate_roots.len(),
        node_count: bundle.graph.node_count(),
        edge_count: bundle.graph.edge_count(),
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
        files,
        total_changed_functions,
        files_with_function_hits,
        phase2: Some(phase2),
        phase3,
    })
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
