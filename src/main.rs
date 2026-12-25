/// main.rs — ChangeLens CLI entry point
///
/// ChangeLens analyses a Git diff between two commits and reports:
/// 1. Which Rust functions changed (Phase 1, reading directly from Git blobs).
/// 2. Which functions are potentially impacted via the target-commit
///    dependency graph and two-pass reverse BFS (Phase 2, unless `--no-graph`).
///
/// # Usage
/// ```
/// changelens --repo <path> --from <base-ref> --to <target-ref> [--no-graph]
/// ```
///
/// # Notes
/// - Potential impact indicates static caller reachability, not a confirmed
///   runtime bug.
/// - Unresolved calls are reported separately and never propagated as impact.
mod diff;
mod git;
mod graph;
mod impact;
mod parser;
mod scorer;

use anyhow::{Context, Result};
use clap::Parser;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// CLI argument definition
// ---------------------------------------------------------------------------

/// ChangeLens — Explainable AI Change-Impact Analyzer
///
/// Compares two Git references, detects changed Rust functions, and reports
/// potentially impacted callers using conservative static analysis.
#[derive(Parser, Debug)]
#[command(
    name = "changelens",
    version,
    about = "Detect changed Rust functions and analyze static caller impact between two Git refs"
)]
struct Cli {
    /// Path to the Git repository root. Defaults to the current directory.
    #[arg(long, short, default_value = ".")]
    repo: PathBuf,

    /// The base (older) Git reference — a branch name, tag, commit SHA,
    /// or relative ref such as HEAD~1.
    #[arg(long, short = 'f', default_value = "HEAD~1")]
    from: String,

    /// The target (newer) Git reference. Defaults to HEAD.
    #[arg(long, short = 't', default_value = "HEAD")]
    to: String,

    /// Skip Phase 2 dependency graph construction and impact analysis.
    #[arg(long, default_value_t = false)]
    no_graph: bool,

    /// Skip Phase 3 risk evidence collection and scoring.
    #[arg(long, default_value_t = false)]
    no_risk: bool,
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

fn main() {
    let cli = Cli::parse();
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();

    if let Err(e) = run_to_writer(&cli, &mut handle) {
        let _ = handle.flush();
        eprintln!("Error: {e:#}");
        std::process::exit(1);
    }
}

/// Collected Phase 1 results for a single changed Rust file.
struct FileChangeSummary {
    file_diff: git::FileDiff,
    old_changed: Vec<diff::ChangedFunction>,
    new_changed: Vec<diff::ChangedFunction>,
}

/// Core analysis pipeline writing deterministic output to `out`.
fn run_to_writer(cli: &Cli, out: &mut impl Write) -> Result<()> {
    writeln!(
        out,
        "ChangeLens — analysing {} ({} → {})\n",
        cli.repo.display(),
        cli.from,
        cli.to
    )?;

    // --- 1. Collect changed files from Git ---------------------------------
    let file_diffs = git::get_changed_files(&cli.repo, &cli.from, &cli.to)
        .context("Failed to retrieve changed files from Git")?;

    if file_diffs.is_empty() {
        writeln!(
            out,
            "No changed files found between '{}' and '{}'.",
            cli.from, cli.to
        )?;
        return Ok(());
    }

    // --- 2. Phase 1: Analyse each changed Rust file ------------------------
    let mut total_functions: usize = 0;
    let mut files_with_hits: usize = 0;
    let mut summaries: Vec<FileChangeSummary> = Vec::new();

    for file_diff in file_diffs {
        let is_rust_new = file_diff.new_path.ends_with(".rs");
        let is_rust_old = file_diff.old_path.ends_with(".rs");
        if !is_rust_new && !is_rust_old {
            continue;
        }

        // Display header: show both paths for renames, single path otherwise.
        if file_diff.old_path != file_diff.new_path
            && !file_diff.old_path.is_empty()
            && !file_diff.new_path.is_empty()
        {
            writeln!(
                out,
                "📄  {} → {}  [renamed]",
                file_diff.old_path, file_diff.new_path
            )?;
        } else {
            let display_path = if file_diff.new_path.is_empty() {
                &file_diff.old_path
            } else {
                &file_diff.new_path
            };
            let label = match file_diff.status {
                git::DiffStatus::Added => " [added]",
                git::DiffStatus::Deleted => " [deleted]",
                _ => "",
            };
            writeln!(out, "📄  {}{}", display_path, label)?;
        }

        let mut old_changed: Vec<diff::ChangedFunction> = Vec::new();
        let mut new_changed: Vec<diff::ChangedFunction> = Vec::new();
        let mut old_hits: BTreeSet<String> = BTreeSet::new();
        let mut new_hits: BTreeSet<String> = BTreeSet::new();

        // Old-side analysis (deletions / replacements in base commit).
        if !file_diff.old_ranges.is_empty() && is_rust_old {
            match git::read_blob(&cli.repo, &cli.from, &file_diff.old_path) {
                Ok(source) => match parser::extract_functions(&source) {
                    Ok(functions) => {
                        old_changed =
                            diff::find_changed_functions(&functions, &file_diff.old_ranges);
                        for f in &old_changed {
                            old_hits.insert(f.name.clone());
                        }
                    }
                    Err(e) => writeln!(out, "    ⚠  Could not parse old version: {e}")?,
                },
                Err(e) => writeln!(out, "    ⚠  Could not read old blob: {e}")?,
            }
        }

        // New-side analysis (additions / replacements in target commit).
        if !file_diff.new_ranges.is_empty() && is_rust_new {
            match git::read_blob(&cli.repo, &cli.to, &file_diff.new_path) {
                Ok(source) => match parser::extract_functions(&source) {
                    Ok(functions) => {
                        new_changed =
                            diff::find_changed_functions(&functions, &file_diff.new_ranges);
                        for f in &new_changed {
                            new_hits.insert(f.name.clone());
                        }
                    }
                    Err(e) => writeln!(out, "    ⚠  Could not parse new version: {e}")?,
                },
                Err(e) => writeln!(out, "    ⚠  Could not read new blob: {e}")?,
            }
        }

        let all_names: BTreeSet<&String> = old_hits.iter().chain(new_hits.iter()).collect();
        if all_names.is_empty() {
            writeln!(out, "    (changes are outside any function body)")?;
        } else {
            for name in &all_names {
                let label = match (old_hits.contains(*name), new_hits.contains(*name)) {
                    (true, true) => "[modified]",
                    (true, false) => "[deleted]",
                    (false, true) => "[added]",
                    (false, false) => unreachable!(),
                };
                writeln!(out, "    ✏  {name} {label}")?;
            }
            total_functions += all_names.len();
            files_with_hits += 1;
        }

        if !file_diff.old_ranges.is_empty() {
            let display: Vec<String> = file_diff
                .old_ranges
                .iter()
                .map(|r| format!("{}-{}", r.start, r.end))
                .collect();
            writeln!(out, "    Old ranges: [{}]", display.join(", "))?;
        }
        if !file_diff.new_ranges.is_empty() {
            let display: Vec<String> = file_diff
                .new_ranges
                .iter()
                .map(|r| format!("{}-{}", r.start, r.end))
                .collect();
            writeln!(out, "    New ranges: [{}]", display.join(", "))?;
        }
        writeln!(out)?;

        summaries.push(FileChangeSummary {
            file_diff,
            old_changed,
            new_changed,
        });
    }

    // --- 3. Phase 1 summary ------------------------------------------------
    writeln!(
        out,
        "Summary: {} function(s) modified across {} Rust file(s).",
        total_functions, files_with_hits
    )?;

    if cli.no_graph {
        return Ok(());
    }

    // --- 4. Phase 2: Dependency graph & BFS impact analysis ----------------
    run_phase2_impact(cli, &summaries, out)
}

fn run_phase2_impact(
    cli: &Cli,
    summaries: &[FileChangeSummary],
    out: &mut impl Write,
) -> Result<()> {
    writeln!(
        out,
        "\n--- Dependency Graph & Impact Analysis (target: {}) ---",
        cli.to
    )?;
    writeln!(
        out,
        "Note: Potential impact indicates static caller reachability, not a confirmed runtime bug."
    )?;

    let rs_files = git::list_rs_files(&cli.repo, &cli.to)
        .with_context(|| format!("Failed to list Rust files at '{}'", cli.to))?;
    let crate_roots = graph::discover_crate_roots(&rs_files);
    let (ownership_map, mut mod_diagnostics) =
        graph::resolve_module_ownership(&cli.repo, &cli.to, &rs_files, &crate_roots)
            .with_context(|| format!("Failed to resolve module ownership at '{}'", cli.to))?;
    let bundle = graph::build_graph(&cli.repo, &cli.to)
        .with_context(|| format!("Failed to build dependency graph at '{}'", cli.to))?;

    // Map Phase 1 changed functions into ChangedFunctionRefs and SkippedChanged entries.
    let mut changed_refs: Vec<impact::ChangedFunctionRef> = Vec::new();
    let mut extra_skipped: Vec<impact::SkippedChanged> = Vec::new();
    let no_crates = crate_roots.is_empty();

    for summary in summaries {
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
        // references from old-commit line numbers and never suppress old-side
        // entries when a same-named function appears on the new side.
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

    // Deduplicate and deterministically sort changed_refs.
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

    // Reuse Step 2d match_changed_ref for reporting new-side match confidence
    // and find_impacted for BFS (which also maps every DiffSide::Old ref to
    // SkippedChanged { FunctionDeletedOrMoved } per R14 §15.2).
    let match_entries: Vec<(&impact::ChangedFunctionRef, impact::MatchResult)> = changed_refs
        .iter()
        .filter(|r| r.side == impact::DiffSide::New)
        .map(|r| (r, impact::match_changed_ref(&bundle, r)))
        .collect();

    let impact_result = impact::find_impacted(&bundle, &changed_refs);

    // Merge and deterministically sort skipped_changed entries.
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

    writeln!(
        out,
        "Graph ({}): {} function(s), {} resolved call edge(s), {} unresolved call(s), {} crate root(s).",
        bundle.snapshot_ref,
        bundle.graph.node_count(),
        bundle.graph.edge_count(),
        bundle.unresolved_calls.len(),
        crate_roots.len()
    )?;
    if no_crates {
        writeln!(
            out,
            "Warning: No crate roots discovered at '{}'; cross-file impact is unavailable.",
            cli.to
        )?;
    }

    // Matched changed functions.
    writeln!(out, "\nMatched changed functions:")?;
    if match_entries.is_empty() {
        writeln!(out, "  (none)")?;
    } else {
        for (cref, m) in &match_entries {
            let ownership_note = match ownership_map.get(&cref.file) {
                Some(graph::FileOwnership::Unowned) => " [unowned file]",
                Some(graph::FileOwnership::SharedBy(_)) => " [shared file]",
                Some(graph::FileOwnership::OwnedBy(co))
                    if co.crate_id.confidence == parser::CrateConfidence::Heuristic =>
                {
                    " [heuristic crate]"
                }
                _ => "",
            };
            match m {
                impact::MatchResult::Confirmed(id) => {
                    writeln!(
                        out,
                        "  [confirmed] {} (lines {}-{}){}",
                        format_symbol(id),
                        cref.start_line,
                        cref.end_line,
                        ownership_note
                    )?;
                }
                impact::MatchResult::Probable(id) => {
                    writeln!(
                        out,
                        "  [probable] {} (lines {}-{}){}",
                        format_symbol(id),
                        cref.start_line,
                        cref.end_line,
                        ownership_note
                    )?;
                }
                impact::MatchResult::Ambiguous(candidates) => {
                    writeln!(
                        out,
                        "  [ambiguous] {}::{} (lines {}-{}, {} candidate(s)){}",
                        cref.file,
                        cref.fn_name,
                        cref.start_line,
                        cref.end_line,
                        candidates.len(),
                        ownership_note
                    )?;
                }
                impact::MatchResult::NotFound => {
                    writeln!(
                        out,
                        "  [not found] {}::{} (lines {}-{}){}",
                        cref.file, cref.fn_name, cref.start_line, cref.end_line, ownership_note
                    )?;
                }
            }
        }
    }

    // Partition impacted functions into direct (1 hop) and indirect (>= 2 hops).
    let direct: Vec<&impact::ImpactedFunction> = impact_result
        .impacted
        .iter()
        .filter(|i| i.path_to_changed.len() == 1)
        .collect();
    let indirect: Vec<&impact::ImpactedFunction> = impact_result
        .impacted
        .iter()
        .filter(|i| i.path_to_changed.len() >= 2)
        .collect();

    // Direct impacts.
    writeln!(out, "\nDirectly impacted functions ({}):", direct.len())?;
    if direct.is_empty() {
        writeln!(out, "  (none)")?;
    } else {
        for imp in &direct {
            writeln!(
                out,
                "  - {} (lines {}-{})",
                format_symbol(&imp.id),
                imp.start_line,
                imp.end_line
            )?;
            if let Some(step) = imp.path_to_changed.first() {
                writeln!(
                    out,
                    "      via {}:{}:{}",
                    step.call_site_file, step.call_site_start_line, step.call_site_start_col
                )?;
            }
        }
    }

    // Indirect impacts.
    writeln!(out, "\nIndirectly impacted functions ({}):", indirect.len())?;
    if indirect.is_empty() {
        writeln!(out, "  (none)")?;
    } else {
        for imp in &indirect {
            writeln!(
                out,
                "  - {} (lines {}-{}, {} hops)",
                format_symbol(&imp.id),
                imp.start_line,
                imp.end_line,
                imp.path_to_changed.len()
            )?;
            let steps: Vec<String> = imp
                .path_to_changed
                .iter()
                .map(|s| {
                    format!(
                        "{} ({}:{}:{})",
                        format_symbol(&s.caller_id),
                        s.call_site_file,
                        s.call_site_start_line,
                        s.call_site_start_col
                    )
                })
                .collect();
            writeln!(out, "      path: {}", steps.join(" → "))?;
        }
    }

    // Unresolved calls.
    writeln!(
        out,
        "\nUnresolved calls ({}):",
        impact_result.unresolved_calls.len()
    )?;
    if impact_result.unresolved_calls.is_empty() {
        writeln!(out, "  (none)")?;
    } else {
        for u in &impact_result.unresolved_calls {
            let target_repr = if u.path_prefix.is_empty() {
                u.callee_name.clone()
            } else if u.callee_name.is_empty() {
                u.path_prefix.join("::")
            } else {
                format!("{}::{}", u.path_prefix.join("::"), u.callee_name)
            };
            writeln!(
                out,
                "  - {} calls '{}' at {}:{}:{} [{:?}]",
                format_symbol(&u.caller_id),
                target_repr,
                u.call_site_file,
                u.call_site_start_line,
                u.call_site_start_col,
                u.reason
            )?;
            if !u.candidates.is_empty() {
                let cands: Vec<String> = u.candidates.iter().map(format_symbol).collect();
                writeln!(out, "      candidates: {}", cands.join(", "))?;
            }
        }
    }

    // Skipped changes.
    writeln!(out, "\nSkipped changes ({}):", all_skipped.len())?;
    if all_skipped.is_empty() {
        writeln!(out, "  (none)")?;
    } else {
        for s in &all_skipped {
            writeln!(
                out,
                "  - {}::{} ({:?}) [{:?}]",
                s.file, s.fn_name, s.side, s.reason
            )?;
            if !s.candidates.is_empty() {
                let cands: Vec<String> = s.candidates.iter().map(format_symbol).collect();
                writeln!(out, "      candidates: {}", cands.join(", "))?;
            }
        }
    }

    // Module diagnostics (only when present).
    if !mod_diagnostics.is_empty() {
        mod_diagnostics.sort_by(|a, b| {
            (&a.declaring_file, &a.declared_name, &a.crate_id).cmp(&(
                &b.declaring_file,
                &b.declared_name,
                &b.crate_id,
            ))
        });
        // Group duplicate diagnostics per (declaring_file, declared_name, crate_id) cleanly.
        let mut seen: BTreeSet<(&str, &str, &str)> = BTreeSet::new();
        let unique: Vec<&graph::ModuleDiagnostic> = mod_diagnostics
            .iter()
            .filter(|d| {
                seen.insert((
                    d.declaring_file.as_str(),
                    d.declared_name.as_str(),
                    d.crate_id.root_file.as_str(),
                ))
            })
            .collect();

        writeln!(out, "\nModule diagnostics ({}):", unique.len())?;
        for d in unique {
            writeln!(
                out,
                "  - {} declares 'mod {}' [{:?}]",
                d.declaring_file, d.declared_name, d.status
            )?;
        }
    }

    // Final Phase 2 summary.
    writeln!(
        out,
        "\nImpact summary: {} directly impacted, {} indirectly impacted, {} unresolved call(s), {} skipped change(s).",
        direct.len(),
        indirect.len(),
        impact_result.unresolved_calls.len(),
        all_skipped.len()
    )?;

    // --- 5. Phase 3: Risk evidence collection, scoring & reporting ---------
    if cli.no_risk {
        return Ok(());
    }

    run_phase3_risk(
        cli,
        summaries,
        &rs_files,
        &match_entries,
        &impact_result,
        &all_skipped,
        out,
    )
}

fn run_phase3_risk(
    cli: &Cli,
    summaries: &[FileChangeSummary],
    rs_files: &[String],
    match_entries: &[(&impact::ChangedFunctionRef, impact::MatchResult)],
    impact_result: &impact::ImpactResult,
    all_skipped: &[impact::SkippedChanged],
    out: &mut impl Write,
) -> Result<()> {
    // Distinct target-side changed `.rs` files (exclude deleted files).
    let target_files: BTreeSet<String> = summaries
        .iter()
        .filter(|s| s.file_diff.status != git::DiffStatus::Deleted)
        .filter(|s| s.file_diff.new_path.ends_with(".rs"))
        .map(|s| s.file_diff.new_path.clone())
        .collect();

    // Unique matched target-graph SymbolIds (Confirmed + Probable only; never Ambiguous).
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

    let (churn, churn_note) = collect_churn_signal(&cli.repo, &cli.to, &target_files);
    if let Some(note) = churn_note {
        collection_caveats.push(note);
    }

    let (test_protection, test_note) = collect_test_protection_signal(
        &cli.repo,
        &cli.to,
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
    print_risk_assessment(&assessment, &collection_caveats, out)
}

/// Deduplicate impacted functions by `SymbolId` and split into direct (1 hop)
/// vs indirect (> 1 hop) counts without counting parallel edges multiple times.
fn collect_fan_out_signal(impact_result: &impact::ImpactResult) -> scorer::FanOutSignal {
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
fn collect_depth_signal(impact_result: &impact::ImpactResult) -> scorer::DepthSignal {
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
fn collect_churn_signal(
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
fn collect_test_protection_signal(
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

    // Detect inline unit tests in changed target files.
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

    // Determine whether any detectable tests exist in the repository.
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

    // Build conservative identifier tokens from changed file stems and function names.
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

/// Extract Rust code identifier tokens while skipping line comments, block
/// comments, standard string literals, and raw string literals.
fn extract_code_identifiers(source: &str) -> BTreeSet<String> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut tokens = BTreeSet::new();

    while i < len {
        // Line comment: // ...
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment: /* ... */ (supports nesting)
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
        // Raw string literal: r"..." / r#"..."#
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
        // Standard string literal: "..."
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
        // Identifier token: [A-Za-z_][A-Za-z0-9_]*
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

fn print_risk_assessment(
    assessment: &scorer::RiskAssessment,
    collection_caveats: &[String],
    out: &mut impl Write,
) -> Result<()> {
    writeln!(out, "\n=== RISK ASSESSMENT ===")?;
    writeln!(
        out,
        "Risk score is a review-priority heuristic, not a probability that the code contains a bug."
    )?;
    match assessment.score {
        Some(score) => writeln!(out, "Overall score: {score}/100")?,
        None => writeln!(out, "Overall score: Unknown")?,
    }
    writeln!(out, "Risk level: {:?}", assessment.level)?;
    writeln!(
        out,
        "Data completeness: {}%",
        assessment.data_completeness_pct
    )?;

    writeln!(out, "\nFactors:")?;
    for f in &assessment.factors {
        let norm_str = f
            .normalized_score
            .map_or_else(|| "n/a".to_string(), |v| format!("{v}/100"));
        let contrib_str = f
            .weighted_contribution
            .map_or_else(|| "n/a".to_string(), |v| format!("{v}"));
        writeln!(
            out,
            "  - {:?} [{:?}] [{:?}] base_weight={} normalized={} contribution={}",
            f.kind, f.nature, f.status, f.base_weight, norm_str, contrib_str
        )?;
        writeln!(out, "      {}", f.explanation)?;

        for ev in &f.evidence {
            match ev {
                scorer::RiskEvidence::FanOut {
                    unique_impacted_count,
                    direct_impacted_count,
                    indirect_impacted_count,
                } => {
                    writeln!(
                        out,
                        "      evidence: unique={unique_impacted_count}, direct={direct_impacted_count}, indirect={indirect_impacted_count}"
                    )?;
                }
                scorer::RiskEvidence::Depth {
                    max_impact_depth,
                    witness_caller,
                    witness_path,
                } => {
                    if let Some(caller) = witness_caller {
                        let path_str: Vec<String> = witness_path
                            .iter()
                            .map(|s| {
                                format!(
                                    "{} ({}:{}:{})",
                                    format_symbol(&s.caller_id),
                                    s.call_site_file,
                                    s.call_site_start_line,
                                    s.call_site_start_col
                                )
                            })
                            .collect();
                        writeln!(
                            out,
                            "      evidence: max_depth={max_impact_depth}, witness={}, path={}",
                            format_symbol(caller),
                            path_str.join(" → ")
                        )?;
                    } else {
                        writeln!(out, "      evidence: max_depth={max_impact_depth}")?;
                    }
                }
                scorer::RiskEvidence::FileChurn {
                    file,
                    distinct_commit_count,
                    window_days,
                    commits_inspected,
                    truncated,
                    churn_status,
                } => {
                    writeln!(
                        out,
                        "      evidence: {file} commits={distinct_commit_count} window={window_days}d inspected={commits_inspected} truncated={truncated} status={churn_status:?}"
                    )?;
                }
                scorer::RiskEvidence::TestProtection {
                    has_inline_tests,
                    associated_integration_test_files,
                    repo_has_tests,
                } => {
                    let assoc = if associated_integration_test_files.is_empty() {
                        "(none)".to_string()
                    } else {
                        associated_integration_test_files.join(", ")
                    };
                    writeln!(
                        out,
                        "      evidence: inline_tests={has_inline_tests}, repo_has_tests={repo_has_tests}, integration_matches={assoc}"
                    )?;
                    writeln!(
                        out,
                        "      note: static test presence does not establish execution or coverage."
                    )?;
                }
                scorer::RiskEvidence::Unavailable { reason } => {
                    writeln!(out, "      evidence: unavailable ({reason})")?;
                }
            }
        }
    }

    let sf = &assessment.summary_facts;
    writeln!(out, "\nRisk summary facts:")?;
    writeln!(
        out,
        "  matched_changed_functions={} changed_files={} unique_impacted={} max_depth={} unresolved_calls={} skipped_changes={}",
        sf.matched_changed_function_count,
        sf.changed_file_count,
        sf.unique_impacted_function_count,
        sf.max_impact_depth,
        sf.unresolved_call_count,
        sf.skipped_change_count
    )?;

    let mut all_caveats: Vec<&str> = collection_caveats.iter().map(String::as_str).collect();
    all_caveats.extend(assessment.caveats.iter().map(String::as_str));
    if !all_caveats.is_empty() {
        writeln!(out, "\nRisk caveats:")?;
        for c in all_caveats {
            writeln!(out, "  - {c}")?;
        }
    }

    Ok(())
}

/// Format a `SymbolId` deterministically with file, module path, impl context,
/// and crate confidence annotations.
fn format_symbol(id: &parser::SymbolId) -> String {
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

// ---------------------------------------------------------------------------
// Step 2e CLI integration tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    struct TestRepo {
        _dir: tempfile::TempDir,
        repo: git2::Repository,
    }

    impl TestRepo {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("tempdir failed");
            let repo = git2::Repository::init(dir.path()).expect("git init failed");
            {
                let mut config = repo.config().unwrap();
                config.set_str("user.name", "Test").unwrap();
                config.set_str("user.email", "test@test.com").unwrap();
            }
            TestRepo { _dir: dir, repo }
        }

        fn path(&self) -> &Path {
            self._dir.path()
        }

        fn write(&self, rel: &str, content: &str) {
            let full = self.path().join(rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&full, content).unwrap();
            let mut idx = self.repo.index().unwrap();
            idx.add_path(Path::new(rel)).unwrap();
            idx.write().unwrap();
        }

        fn remove(&self, rel: &str) {
            std::fs::remove_file(self.path().join(rel)).unwrap();
            let mut idx = self.repo.index().unwrap();
            idx.remove_path(Path::new(rel)).unwrap();
            idx.write().unwrap();
        }

        fn commit(&self, msg: &str) -> String {
            let sig = self.repo.signature().unwrap();
            let tree_oid = self.repo.index().unwrap().write_tree().unwrap();
            let tree = self.repo.find_tree(tree_oid).unwrap();
            let parents: Vec<git2::Commit> = self
                .repo
                .head()
                .ok()
                .and_then(|h| h.peel_to_commit().ok())
                .map(|c| vec![c])
                .unwrap_or_default();
            let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
            self.repo
                .commit(Some("HEAD"), &sig, &sig, msg, &tree, &parent_refs)
                .unwrap()
                .to_string()
        }

        fn run_cli(&self, from: &str, to: &str, no_graph: bool) -> String {
            self.run_cli_flags(from, to, no_graph, false)
        }

        fn run_cli_flags(&self, from: &str, to: &str, no_graph: bool, no_risk: bool) -> String {
            let cli = Cli {
                repo: self.path().to_path_buf(),
                from: from.to_string(),
                to: to.to_string(),
                no_graph,
                no_risk,
            };
            let mut buf = Vec::new();
            run_to_writer(&cli, &mut buf).expect("run_to_writer failed");
            String::from_utf8(buf).unwrap()
        }
    }

    #[test]
    fn cli_modified_fn_direct_and_indirect_impact() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn calculate_price() -> i32 {\n    10\n}\n\nfn generate_invoice() -> i32 {\n    calculate_price()\n}\n\nfn send_payment() -> i32 {\n    generate_invoice()\n}\n",
        );
        let base = r.commit("base");

        r.write(
            "src/lib.rs",
            "fn calculate_price() -> i32 {\n    20\n}\n\nfn generate_invoice() -> i32 {\n    calculate_price()\n}\n\nfn send_payment() -> i32 {\n    generate_invoice()\n}\n",
        );
        let target = r.commit("target");

        let out = r.run_cli(&base, &target, false);
        assert!(out.contains("calculate_price [modified]"), "{out}");
        assert!(
            out.contains("[confirmed] src/lib.rs::calculate_price"),
            "{out}"
        );
        assert!(out.contains("Directly impacted functions (1):"), "{out}");
        assert!(out.contains("src/lib.rs::generate_invoice"), "{out}");
        assert!(out.contains("via src/lib.rs:6:5"), "{out}");
        assert!(out.contains("Indirectly impacted functions (1):"), "{out}");
        assert!(out.contains("src/lib.rs::send_payment"), "{out}");
        assert!(out.contains("2 hops"), "{out}");
        assert!(out.contains("src/lib.rs:10:5"), "{out}");
        assert!(out.contains("not a confirmed runtime bug"), "{out}");
    }

    #[test]
    fn cli_added_function_reported() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn existing() {}\n");
        let base = r.commit("base");

        r.write("src/lib.rs", "fn existing() {}\n\nfn brand_new() {}\n");
        let target = r.commit("add");

        let out = r.run_cli(&base, &target, false);
        assert!(out.contains("brand_new [added]"), "{out}");
        assert!(out.contains("[confirmed] src/lib.rs::brand_new"), "{out}");
        assert!(out.contains("Directly impacted functions (0):"), "{out}");
        assert!(out.contains("Indirectly impacted functions (0):"), "{out}");
    }

    #[test]
    fn cli_deleted_function_and_deleted_file_skipped() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "mod old;\nfn keep() {}\nfn gone() {}\n");
        r.write("src/old.rs", "pub fn removed_in_file() {}\n");
        let base = r.commit("base");

        r.write("src/lib.rs", "fn keep() {}\n");
        r.remove("src/old.rs");
        let target = r.commit("delete");

        let out = r.run_cli(&base, &target, false);
        assert!(out.contains("gone [deleted]"), "{out}");
        assert!(out.contains("removed_in_file [deleted]"), "{out}");
        assert!(out.contains("[FunctionDeletedOrMoved]"), "{out}");
        assert!(out.contains("[FileDeleted]"), "{out}");
    }

    #[test]
    fn cli_same_name_method_deletion_does_not_misattribute() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct A;\nimpl A {\n    fn save(&self) {}\n}\nstruct B;\nimpl B {\n    fn save(&self) {}\n    fn call_b(&self) {\n        self.save();\n    }\n}\n",
        );
        let base = r.commit("base");

        // Delete only impl A::save; leave impl B::save and impl B::call_b untouched.
        r.write(
            "src/lib.rs",
            "struct A;\nstruct B;\nimpl B {\n    fn save(&self) {}\n    fn call_b(&self) {\n        self.save();\n    }\n}\n",
        );
        let target = r.commit("delete A::save");

        let out = r.run_cli(&base, &target, false);
        assert!(
            out.contains("src/lib.rs::save (Old) [FunctionDeletedOrMoved]"),
            "{out}"
        );
        assert!(
            out.contains("Matched changed functions:\n  (none)"),
            "{out}"
        );
        assert!(!out.contains("src/lib.rs::B::save"), "{out}");
        assert!(!out.contains("src/lib.rs::B::call_b"), "{out}");
        assert!(out.contains("Directly impacted functions (0):"), "{out}");
        assert!(out.contains("Indirectly impacted functions (0):"), "{out}");
    }

    #[test]
    fn cli_same_name_deletion_and_modification_both_reported() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct A;\nimpl A {\n    fn save(&self) {}\n}\nstruct B;\nimpl B {\n    fn save(&self) {\n        let _x = 1;\n    }\n    fn call_b(&self) {\n        self.save();\n    }\n}\n",
        );
        let base = r.commit("base");

        // Delete impl A::save AND modify impl B::save.
        r.write(
            "src/lib.rs",
            "struct A;\nstruct B;\nimpl B {\n    fn save(&self) {\n        let _x = 2;\n    }\n    fn call_b(&self) {\n        self.save();\n    }\n}\n",
        );
        let target = r.commit("delete A::save and modify B::save");

        let out = r.run_cli(&base, &target, false);
        // Deleted old-side save must not be silently dropped.
        assert!(
            out.contains("src/lib.rs::save (Old) [FunctionDeletedOrMoved]"),
            "{out}"
        );
        // Surviving impl B::save must be matched only from its legitimate new-side ref (lines 4-6).
        assert!(
            out.contains("[confirmed] src/lib.rs::B::save (lines 4-6)"),
            "{out}"
        );
        assert!(out.contains("Directly impacted functions (1):"), "{out}");
        assert!(out.contains("src/lib.rs::B::call_b"), "{out}");
    }

    #[test]
    fn cli_pure_body_deletion_follows_r14_old_side_rule() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn target() {\n    let _a = 1;\n    let _b = 2;\n}\nfn caller() {\n    target();\n}\n",
        );
        let base = r.commit("base");

        // Pure line deletion inside target(); no new-side hunk exists.
        r.write(
            "src/lib.rs",
            "fn target() {\n    let _a = 1;\n}\nfn caller() {\n    target();\n}\n",
        );
        let target = r.commit("pure deletion");

        let out = r.run_cli(&base, &target, false);
        assert!(
            out.contains("src/lib.rs::target (Old) [FunctionDeletedOrMoved]"),
            "{out}"
        );
        assert!(
            out.contains("Matched changed functions:\n  (none)"),
            "{out}"
        );
        assert!(out.contains("Directly impacted functions (0):"), "{out}");
    }

    #[test]
    fn cli_renamed_file_handled() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod alpha;\nfn top() { crate::alpha::work(); }\n",
        );
        r.write(
            "src/alpha.rs",
            "pub fn work() {\n    let _a = 1;\n    let _b = 2;\n    let _c = 3;\n    let _d = 4;\n    let _e = 5;\n}\n",
        );
        let base = r.commit("base");

        r.remove("src/alpha.rs");
        r.write(
            "src/lib.rs",
            "mod beta;\nfn top() { crate::beta::work(); }\n",
        );
        r.write(
            "src/beta.rs",
            "pub fn work() {\n    let _a = 10;\n    let _b = 2;\n    let _c = 3;\n    let _d = 4;\n    let _e = 5;\n}\n",
        );
        let target = r.commit("rename");

        let out = r.run_cli(&base, &target, false);
        assert!(
            out.contains("src/alpha.rs → src/beta.rs  [renamed]"),
            "{out}"
        );
        assert!(out.contains("work [modified]"), "{out}");
        assert!(out.contains("[confirmed] src/beta.rs::beta::work"), "{out}");
        assert!(out.contains("src/lib.rs::top"), "{out}");
    }

    #[test]
    fn cli_multiple_changed_functions() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn a() {\n    let _x = 1;\n}\nfn b() {\n    let _y = 2;\n}\nfn call_a() {\n    a();\n}\nfn call_b() {\n    b();\n}\n",
        );
        let base = r.commit("base");

        r.write(
            "src/lib.rs",
            "fn a() {\n    let _x = 10;\n}\nfn b() {\n    let _y = 20;\n}\nfn call_a() {\n    a();\n}\nfn call_b() {\n    b();\n}\n",
        );
        let target = r.commit("modify both");

        let out = r.run_cli(&base, &target, false);
        assert!(out.contains("a [modified]"), "{out}");
        assert!(out.contains("b [modified]"), "{out}");
        assert!(out.contains("Directly impacted functions (2):"), "{out}");
        assert!(out.contains("src/lib.rs::call_a"), "{out}");
        assert!(out.contains("src/lib.rs::call_b"), "{out}");
    }

    #[test]
    fn cli_ambiguous_matching_reported_in_skipped() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn dup() {\n    let _x = 1;\n}\nfn dup() {\n    let _y = 2;\n}\n",
        );
        let base = r.commit("base");

        // Shift lines of dup by adding a comment header and modify first dup body.
        r.write(
            "src/lib.rs",
            "// header\nfn dup() {\n    let _x = 10;\n}\nfn dup() {\n    let _y = 2;\n}\n",
        );
        let target = r.commit("shift dup");

        let out = r.run_cli(&base, &target, false);
        // Line shift on duplicate name: exact match confirms line 2 dup if start_line matches;
        // verify tool handles duplicate-name changes without panicking.
        assert!(out.contains("Matched changed functions:"), "{out}");

        // Direct check of ambiguous matching via a shifted ChangedFunctionRef against the same graph.
        let bundle = graph::build_graph(r.path(), &target).unwrap();
        let cref = impact::ChangedFunctionRef {
            fn_name: "dup".into(),
            file: "src/lib.rs".into(),
            start_line: 99,
            end_line: 101,
            side: impact::DiffSide::New,
        };
        let res = impact::find_impacted(&bundle, &[cref]);
        assert_eq!(res.skipped_changed.len(), 1);
        assert_eq!(
            res.skipped_changed[0].reason,
            impact::SkippedReason::AmbiguousMatch
        );
    }

    #[test]
    fn cli_unresolved_external_call_kept_separate() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "use std::fs::read_to_string;\nfn helper() {}\nfn caller() {\n    read_to_string(\"x\");\n    helper();\n}\n",
        );
        let base = r.commit("base");

        r.write(
            "src/lib.rs",
            "use std::fs::read_to_string;\nfn helper() {\n    let _z = 1;\n}\nfn caller() {\n    read_to_string(\"x\");\n    helper();\n}\n",
        );
        let target = r.commit("modify");

        let out = r.run_cli(&base, &target, false);
        assert!(out.contains("Unresolved calls (1):"), "{out}");
        assert!(out.contains("read_to_string"), "{out}");
        assert!(out.contains("UnresolvableImport"), "{out}");
        assert!(out.contains("Directly impacted functions (1):"), "{out}");
        assert!(out.contains("src/lib.rs::caller"), "{out}");
    }

    #[test]
    fn cli_no_graph_skips_phase2() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn a() {}\nfn b() { a(); }\n");
        let base = r.commit("base");

        r.write(
            "src/lib.rs",
            "fn a() {\n    let _x = 1;\n}\nfn b() { a(); }\n",
        );
        let target = r.commit("modify");

        let out = r.run_cli(&base, &target, true);
        assert!(out.contains("a [modified]"), "{out}");
        assert!(out.contains("Summary:"), "{out}");
        assert!(!out.contains("Dependency Graph & Impact Analysis"), "{out}");
        assert!(!out.contains("Directly impacted functions"), "{out}");
    }

    #[test]
    fn cli_empty_and_unrelated_changes() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn a() {}\n");
        r.write("README.md", "hello\n");
        let base = r.commit("base");

        // Empty diff (same ref).
        let empty = r.run_cli(&base, &base, false);
        assert!(empty.contains("No changed files found"), "{empty}");

        // Non-Rust change only.
        r.write("README.md", "updated\n");
        let docs = r.commit("docs");
        let unrelated = r.run_cli(&base, &docs, false);
        assert!(
            unrelated.contains("Summary: 0 function(s) modified across 0 Rust file(s)."),
            "{unrelated}"
        );
        assert!(
            unrelated.contains("Directly impacted functions (0):"),
            "{unrelated}"
        );
    }

    #[test]
    fn cli_deterministic_output() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod a;\nmod b;\nfn root() { crate::a::one(); }\n",
        );
        r.write("src/a.rs", "pub fn one() {\n    crate::b::two();\n}\n");
        r.write("src/b.rs", "pub fn two() {}\n");
        let base = r.commit("base");

        r.write("src/b.rs", "pub fn two() {\n    let _x = 1;\n}\n");
        let target = r.commit("change two");

        let out1 = r.run_cli(&base, &target, false);
        let out2 = r.run_cli(&base, &target, false);
        assert_eq!(out1, out2);
    }

    #[test]
    fn cli_no_crate_roots_reports_crate_not_discovered() {
        let r = TestRepo::new();
        r.write("orphan.rs", "fn lonely() {}\n");
        let base = r.commit("base");

        r.write("orphan.rs", "fn lonely() {\n    let _x = 1;\n}\n");
        let target = r.commit("modify orphan");

        let out = r.run_cli(&base, &target, false);
        assert!(out.contains("No crate roots discovered"), "{out}");
        assert!(out.contains("[CrateNotDiscovered]"), "{out}");
    }

    // -----------------------------------------------------------------------
    // Phase 3 Step 3c regression tests
    // -----------------------------------------------------------------------

    #[test]
    fn phase3_default_runs_risk_and_includes_all_factors_and_caveats() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn leaf() {}\nfn mid() {\n    leaf();\n}\nfn top() {\n    mid();\n}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
        );
        let base = r.commit("base");
        r.write(
            "src/lib.rs",
            "fn leaf() {\n    let _x = 1;\n}\nfn mid() {\n    leaf();\n}\nfn top() {\n    mid();\n}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
        );
        let target = r.commit("modify leaf");

        let out = r.run_cli_flags(&base, &target, false, false);
        assert!(out.contains("=== RISK ASSESSMENT ==="), "{out}");
        assert!(
            out.contains(
                "Risk score is a review-priority heuristic, not a probability that the code contains a bug."
            ),
            "{out}"
        );
        assert!(
            out.contains("DependencyFanOut [MeasuredFact] [Available]"),
            "{out}"
        );
        assert!(
            out.contains("ImpactDepth [MeasuredFact] [Available]"),
            "{out}"
        );
        assert!(
            out.contains("CodeChurn [MeasuredFact] [Available]"),
            "{out}"
        );
        assert!(
            out.contains("TestProtection [Heuristic] [Available]"),
            "{out}"
        );
        assert!(out.contains("unique=2, direct=1, indirect=1"), "{out}");
        assert!(out.contains("max_depth=2"), "{out}");
        assert!(
            out.contains("static test presence does not establish execution or coverage"),
            "{out}"
        );
        assert!(out.contains("Risk summary facts:"), "{out}");
        assert!(out.contains("matched_changed_functions=1"), "{out}");
        assert!(out.contains("changed_files=1"), "{out}");
        assert!(out.contains("unique_impacted=2"), "{out}");
    }

    #[test]
    fn phase3_no_risk_skips_risk_section_and_no_graph_skips_both() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn a() {}\nfn b() { a(); }\n");
        let base = r.commit("base");
        r.write(
            "src/lib.rs",
            "fn a() {\n    let _x = 1;\n}\nfn b() { a(); }\n",
        );
        let target = r.commit("modify");

        let no_risk = r.run_cli_flags(&base, &target, false, true);
        assert!(
            no_risk.contains("Dependency Graph & Impact Analysis"),
            "{no_risk}"
        );
        assert!(!no_risk.contains("=== RISK ASSESSMENT ==="), "{no_risk}");

        let no_graph = r.run_cli_flags(&base, &target, true, false);
        assert!(
            !no_graph.contains("Dependency Graph & Impact Analysis"),
            "{no_graph}"
        );
        assert!(!no_graph.contains("=== RISK ASSESSMENT ==="), "{no_graph}");
    }

    #[test]
    fn phase3_fan_out_counts_unique_not_parallel_edges_and_depth_witness_is_deterministic() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn leaf() {}\nfn alpha() {\n    leaf();\n    leaf();\n}\nfn zeta() {\n    leaf();\n}\nfn top_a() {\n    alpha();\n}\nfn top_b() {\n    zeta();\n}\n",
        );
        let _base = r.commit("base");
        r.write(
            "src/lib.rs",
            "fn leaf() {\n    let _x = 1;\n}\nfn alpha() {\n    leaf();\n    leaf();\n}\nfn zeta() {\n    leaf();\n}\nfn top_a() {\n    alpha();\n}\nfn top_b() {\n    zeta();\n}\n",
        );
        let target = r.commit("modify");

        let bundle = graph::build_graph(r.path(), &target).unwrap();
        let cref = impact::ChangedFunctionRef {
            fn_name: "leaf".into(),
            file: "src/lib.rs".into(),
            start_line: 1,
            end_line: 3,
            side: impact::DiffSide::New,
        };
        let imp = impact::find_impacted(&bundle, &[cref]);

        let fan_out = collect_fan_out_signal(&imp);
        assert_eq!(fan_out.unique_impacted_count, 4);
        assert_eq!(fan_out.direct_impacted_count, 2); // alpha, zeta
        assert_eq!(fan_out.indirect_impacted_count, 2); // top_a, top_b

        let depth = collect_depth_signal(&imp);
        assert_eq!(depth.max_impact_depth, 2);
        // Tie at depth 2 between top_a and top_b -> smallest SymbolId (top_a) wins.
        assert_eq!(depth.witness_caller.unwrap().fn_name, "top_a");
    }

    #[test]
    fn phase3_churn_failure_becomes_unavailable_without_crashing() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn a() {}\n");
        let _ = r.commit("base");
        let files: BTreeSet<String> = ["src/lib.rs".to_string()].into_iter().collect();

        let (churn, note) = collect_churn_signal(r.path(), "no-such-ref", &files);
        assert!(churn.is_none());
        assert!(note.unwrap().contains("failed"));
    }

    #[test]
    fn phase3_test_discovery_failure_distinct_from_no_tests() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn lonely() {}\n");
        let base = r.commit("base");
        let rs_files = vec!["src/lib.rs".to_string()];
        let target_files: BTreeSet<String> = ["src/lib.rs".to_string()].into_iter().collect();
        let fn_names: BTreeSet<String> = ["lonely".to_string()].into_iter().collect();

        // Failure case (bad ref): returns None (Unavailable), NOT Some(repo_has_tests=false).
        let (fail_sig, fail_note) = collect_test_protection_signal(
            r.path(),
            "missing-ref",
            &rs_files,
            &target_files,
            &fn_names,
        );
        assert!(fail_sig.is_none());
        assert!(fail_note.unwrap().contains("failed"));

        // Valid repo with zero detectable tests: returns Some with repo_has_tests = false.
        let (ok_sig, ok_note) =
            collect_test_protection_signal(r.path(), &base, &rs_files, &target_files, &fn_names);
        assert!(ok_note.is_none());
        let sig = ok_sig.unwrap();
        assert!(!sig.repo_has_tests);
        assert!(!sig.has_inline_tests);
        assert!(sig.associated_integration_test_files.is_empty());
    }

    #[test]
    fn phase3_integration_test_association_uses_identifier_tokens() {
        let r = TestRepo::new();
        r.write("src/invoice.rs", "pub fn invoice() {}\n");
        r.write("src/lib.rs", "pub mod invoice;\n");
        r.write(
            "tests/real_match.rs",
            "#[test]\nfn calls_it() { invoice(); }\n",
        );
        r.write(
            "tests/substring_only.rs",
            "// invoice\n#[test]\nfn other() { let _s = \"invoice\"; let invoice_item = 1; let _ = invoice_item; }\n",
        );
        let target = r.commit("init");

        let rs_files = git::list_rs_files(r.path(), &target).unwrap();
        let target_files: BTreeSet<String> = ["src/invoice.rs".to_string()].into_iter().collect();
        let fn_names: BTreeSet<String> = ["invoice".to_string()].into_iter().collect();

        let (sig, note) =
            collect_test_protection_signal(r.path(), &target, &rs_files, &target_files, &fn_names);
        assert!(note.is_none());
        let sig = sig.unwrap();
        assert!(sig.repo_has_tests);
        assert_eq!(
            sig.associated_integration_test_files,
            vec!["tests/real_match.rs".to_string()]
        );
    }

    #[test]
    fn phase3_partial_churn_excluded_in_cli_report() {
        let mut files: BTreeMap<String, usize> = BTreeMap::new();
        files.insert("src/lib.rs".into(), 5);
        let signals = scorer::ScoringSignals {
            fan_out: Some(scorer::FanOutSignal {
                unique_impacted_count: 0,
                direct_impacted_count: 0,
                indirect_impacted_count: 0,
            }),
            depth: Some(scorer::DepthSignal {
                max_impact_depth: 0,
                witness_caller: None,
                witness_path: Vec::new(),
            }),
            churn: Some(scorer::ChurnSignal {
                files: files
                    .into_iter()
                    .map(|(file, distinct_commit_count)| scorer::FileChurnEntry {
                        file,
                        distinct_commit_count,
                    })
                    .collect(),
                window_days: 90,
                commits_inspected: 500,
                truncated: true,
                status: git::ChurnStatus::Partial,
            }),
            test_protection: Some(scorer::TestProtectionSignal {
                has_inline_tests: true,
                associated_integration_test_files: Vec::new(),
                repo_has_tests: true,
            }),
            summary_facts: scorer::RiskSummaryFacts {
                matched_changed_function_count: 1,
                changed_file_count: 1,
                unique_impacted_function_count: 0,
                max_impact_depth: 0,
                unresolved_call_count: 0,
                skipped_change_count: 0,
            },
        };
        let assessment = scorer::score_from_signals(&signals);
        let mut buf = Vec::new();
        print_risk_assessment(&assessment, &[], &mut buf).unwrap();
        let out = String::from_utf8(buf).unwrap();
        assert!(
            out.contains(
                "CodeChurn [MeasuredFact] [Partial] base_weight=25 normalized=n/a contribution=n/a"
            ),
            "{out}"
        );
        assert!(out.contains("Data completeness: 75%"), "{out}");
    }

    // -----------------------------------------------------------------------
    // Step 3c targeted fix tests: unmeasurable vs measured-zero impact
    // -----------------------------------------------------------------------

    #[test]
    fn phase3_all_skipped_crate_not_discovered_marks_impact_unavailable() {
        let r = TestRepo::new();
        r.write("math.rs", "fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n");
        let base = r.commit("base");

        r.write(
            "math.rs",
            "fn add(a: i32, b: i32) -> i32 {\n    a + b + 1\n}\n",
        );
        let target = r.commit("modify math");

        let out = r.run_cli_flags(&base, &target, false, false);
        assert!(
            out.contains("DependencyFanOut [MeasuredFact] [Unavailable] base_weight=35 normalized=n/a contribution=n/a"),
            "{out}"
        );
        assert!(
            out.contains("ImpactDepth [MeasuredFact] [Unavailable] base_weight=25 normalized=n/a contribution=n/a"),
            "{out}"
        );
        // Independent evidence remains evaluated and available.
        assert!(
            out.contains("CodeChurn [MeasuredFact] [Available]"),
            "{out}"
        );
        assert!(
            out.contains("TestProtection [Heuristic] [Available]"),
            "{out}"
        );
        // Completeness excludes fan-out (35) and depth (25) -> 40%.
        assert!(out.contains("Data completeness: 40%"), "{out}");
        assert!(out.contains("matched_changed_functions=0"), "{out}");
        assert!(out.contains("skipped_changes=2"), "{out}");
        assert!(
            out.contains("crate/graph discovery skipped the relevant changes"),
            "{out}"
        );
    }

    #[test]
    fn phase3_matched_fn_with_no_callers_keeps_zero_as_available() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn isolated() -> i32 {\n    1\n}\n");
        let base = r.commit("base");

        r.write("src/lib.rs", "fn isolated() -> i32 {\n    2\n}\n");
        let target = r.commit("modify isolated");

        let out = r.run_cli_flags(&base, &target, false, false);
        assert!(
            out.contains("DependencyFanOut [MeasuredFact] [Available] base_weight=35 normalized=0/100 contribution=0"),
            "{out}"
        );
        assert!(
            out.contains("ImpactDepth [MeasuredFact] [Available] base_weight=25 normalized=0/100 contribution=0"),
            "{out}"
        );
        assert!(out.contains("Data completeness: 100%"), "{out}");
        assert!(out.contains("matched_changed_functions=1"), "{out}");
        assert!(out.contains("unique_impacted=0 max_depth=0"), "{out}");
    }

    #[test]
    fn phase3_matched_fn_with_callers_preserves_fan_out_and_depth() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn leaf() {}\nfn mid() {\n    leaf();\n}\nfn top() {\n    mid();\n}\n",
        );
        let base = r.commit("base");

        r.write(
            "src/lib.rs",
            "fn leaf() {\n    let _x = 1;\n}\nfn mid() {\n    leaf();\n}\nfn top() {\n    mid();\n}\n",
        );
        let target = r.commit("modify leaf");

        let out = r.run_cli_flags(&base, &target, false, false);
        assert!(
            out.contains(
                "DependencyFanOut [MeasuredFact] [Available] base_weight=35 normalized=20/100"
            ),
            "{out}"
        );
        assert!(
            out.contains("ImpactDepth [MeasuredFact] [Available] base_weight=25 normalized=40/100"),
            "{out}"
        );
        assert!(out.contains("unique_impacted=2 max_depth=2"), "{out}");
        assert!(out.contains("Data completeness: 100%"), "{out}");
    }

    #[test]
    fn phase3_mixed_matched_and_skipped_preserves_both() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn kept() -> i32 {\n    1\n}\nfn caller() -> i32 {\n    kept()\n}\nfn gone() {}\n",
        );
        let base = r.commit("base");

        r.write(
            "src/lib.rs",
            "fn kept() -> i32 {\n    2\n}\nfn caller() -> i32 {\n    kept()\n}\n",
        );
        let target = r.commit("modify kept and delete gone");

        let out = r.run_cli_flags(&base, &target, false, false);
        assert!(
            out.contains("DependencyFanOut [MeasuredFact] [Available]"),
            "{out}"
        );
        assert!(
            out.contains("ImpactDepth [MeasuredFact] [Available]"),
            "{out}"
        );
        assert!(out.contains("matched_changed_functions=1"), "{out}");
        assert!(out.contains("unique_impacted=1 max_depth=1"), "{out}");
        assert!(out.contains("skipped_changes=2"), "{out}");
        assert!(
            out.contains("2 skipped change(s) have no target-graph match"),
            "{out}"
        );
    }

    #[test]
    fn phase3_ambiguous_match_only_marks_impact_unavailable() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn dup() {}\nfn dup() {}\n");
        let target = r.commit("init");
        let rs_files = git::list_rs_files(r.path(), &target).unwrap();
        let bundle = graph::build_graph(r.path(), &target).unwrap();

        let cref = impact::ChangedFunctionRef {
            fn_name: "dup".into(),
            file: "src/lib.rs".into(),
            start_line: 99,
            end_line: 101,
            side: impact::DiffSide::New,
        };
        let match_entries = vec![(&cref, impact::match_changed_ref(&bundle, &cref))];
        let impact_result = impact::find_impacted(&bundle, std::slice::from_ref(&cref));
        assert_eq!(impact_result.skipped_changed.len(), 1);
        assert_eq!(
            impact_result.skipped_changed[0].reason,
            impact::SkippedReason::AmbiguousMatch
        );

        let cli = Cli {
            repo: r.path().to_path_buf(),
            from: target.clone(),
            to: target,
            no_graph: false,
            no_risk: false,
        };
        let summaries = vec![FileChangeSummary {
            file_diff: git::FileDiff {
                old_path: "src/lib.rs".into(),
                new_path: "src/lib.rs".into(),
                status: git::DiffStatus::Modified,
                old_ranges: Vec::new(),
                new_ranges: Vec::new(),
            },
            old_changed: Vec::new(),
            new_changed: Vec::new(),
        }];

        let mut buf = Vec::new();
        run_phase3_risk(
            &cli,
            &summaries,
            &rs_files,
            &match_entries,
            &impact_result,
            &impact_result.skipped_changed,
            &mut buf,
        )
        .unwrap();
        let out = String::from_utf8(buf).unwrap();

        assert!(
            out.contains("DependencyFanOut [MeasuredFact] [Unavailable] base_weight=35 normalized=n/a contribution=n/a"),
            "{out}"
        );
        assert!(
            out.contains("ImpactDepth [MeasuredFact] [Unavailable] base_weight=25 normalized=n/a contribution=n/a"),
            "{out}"
        );
        assert!(out.contains("Data completeness: 40%"), "{out}");
        assert!(out.contains("matched_changed_functions=0"), "{out}");
        assert!(out.contains("skipped_changes=1"), "{out}");
        assert!(out.contains("all changed items were skipped"), "{out}");
    }

    #[test]
    fn phase3_file_deleted_only_marks_impact_unavailable() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "mod old;\n");
        r.write("src/old.rs", "pub fn removed() {}\n");
        let base = r.commit("base");

        r.write("src/lib.rs", "mod old;\n");
        r.remove("src/old.rs");
        let target = r.commit("delete file");

        // Keep only the deleted file change so matched_ids is empty and only FileDeleted is skipped.
        let cli = Cli {
            repo: r.path().to_path_buf(),
            from: base.clone(),
            to: target.clone(),
            no_graph: false,
            no_risk: false,
        };
        let rs_files = git::list_rs_files(r.path(), &target).unwrap();
        let bundle = graph::build_graph(r.path(), &target).unwrap();
        let impact_result = impact::find_impacted(&bundle, &[]);
        let skipped = vec![impact::SkippedChanged {
            fn_name: "removed".into(),
            file: "src/old.rs".into(),
            side: impact::DiffSide::Old,
            reason: impact::SkippedReason::FileDeleted,
            candidates: Vec::new(),
        }];
        let summaries = vec![FileChangeSummary {
            file_diff: git::FileDiff {
                old_path: "src/old.rs".into(),
                new_path: String::new(),
                status: git::DiffStatus::Deleted,
                old_ranges: Vec::new(),
                new_ranges: Vec::new(),
            },
            old_changed: Vec::new(),
            new_changed: Vec::new(),
        }];

        let mut buf = Vec::new();
        run_phase3_risk(
            &cli,
            &summaries,
            &rs_files,
            &[],
            &impact_result,
            &skipped,
            &mut buf,
        )
        .unwrap();
        let out = String::from_utf8(buf).unwrap();

        assert!(
            out.contains("DependencyFanOut [MeasuredFact] [Unavailable] base_weight=35 normalized=n/a contribution=n/a"),
            "{out}"
        );
        assert!(
            out.contains("ImpactDepth [MeasuredFact] [Unavailable] base_weight=25 normalized=n/a contribution=n/a"),
            "{out}"
        );
        // No target files for churn/test protection -> all 4 unavailable -> Unknown, 0%.
        assert!(out.contains("Overall score: Unknown"), "{out}");
        assert!(out.contains("Risk level: Unknown"), "{out}");
        assert!(out.contains("Data completeness: 0%"), "{out}");
        assert!(out.contains("matched_changed_functions=0"), "{out}");
        assert!(out.contains("skipped_changes=1"), "{out}");
    }

    #[test]
    fn phase3_function_deleted_or_moved_only_marks_impact_unavailable() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn keep() {}\nfn gone() {}\n");
        let base = r.commit("base");

        r.write("src/lib.rs", "fn keep() {}\n");
        let target = r.commit("delete gone");

        let out = r.run_cli_flags(&base, &target, false, false);
        assert!(
            out.contains("DependencyFanOut [MeasuredFact] [Unavailable] base_weight=35 normalized=n/a contribution=n/a"),
            "{out}"
        );
        assert!(
            out.contains("ImpactDepth [MeasuredFact] [Unavailable] base_weight=25 normalized=n/a contribution=n/a"),
            "{out}"
        );
        assert!(
            out.contains("CodeChurn [MeasuredFact] [Available]"),
            "{out}"
        );
        assert!(
            out.contains("TestProtection [Heuristic] [Available]"),
            "{out}"
        );
        assert!(out.contains("Data completeness: 40%"), "{out}");
        assert!(out.contains("matched_changed_functions=0"), "{out}");
        assert!(out.contains("skipped_changes=1"), "{out}");
        assert!(out.contains("all changed items were skipped"), "{out}");
    }
}
