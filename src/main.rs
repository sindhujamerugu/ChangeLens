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

use anyhow::{Context, Result};
use clap::Parser;
use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;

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
    let mut all_skipped: Vec<impact::SkippedChanged> = impact_result.skipped_changed;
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
            let cli = Cli {
                repo: self.path().to_path_buf(),
                from: from.to_string(),
                to: to.to_string(),
                no_graph,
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
}
