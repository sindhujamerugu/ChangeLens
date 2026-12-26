/// git.rs — Git change detection
///
/// # Responsibility
/// Given a repository path and two Git references, produce a list of changed
/// files together with:
///   - the line ranges that changed on the **old side** (base commit), and
///   - the line ranges that changed on the **new side** (target commit).
///
/// Old-side and new-side ranges are kept separate because they index into
/// different versions of the file.  To identify which function a deletion
/// affected you must parse the *old* blob; to identify which function an
/// addition landed in you parse the *new* blob.
///
/// # Rename detection
/// libgit2's rename detection uses a similarity heuristic.  We enable it
/// explicitly (`find_renames(true)`) so that renamed files appear as
/// `DiffStatus::Renamed` rather than as a deletion + addition pair.
///
/// # Git object reads
/// `read_blob` retrieves a file's content directly from a git tree object.
/// Callers should use it rather than reading from the filesystem so that
/// analysis is independent of the working-tree state.
///
/// # Output ordering
/// Results are stored in a `BTreeMap` keyed by (old_path, new_path) so that
/// repeated runs against the same commits always produce the same output.
use anyhow::{Context, Result, bail};
use git2::{DiffDelta, DiffOptions, Repository};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

// ---------------------------------------------------------------------------
// Public data types
// ---------------------------------------------------------------------------

/// A contiguous range of line numbers (1-based, inclusive on both ends).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineRange {
    /// First changed line (1-based).
    pub start: u32,
    /// Last changed line (1-based, inclusive).
    pub end: u32,
}

/// How a file changed between the two commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffStatus {
    /// File did not exist in base; was created in target.
    Added,
    /// File existed in both; content changed.
    Modified,
    /// File existed in base; was removed in target.
    Deleted,
    /// File was renamed (possibly with content changes too).
    Renamed,
}

/// All diff information for a single file.
///
/// `old_path` and `new_path` are repo-relative, forward-slash separated.
/// For `Added` files `old_path` is empty; for `Deleted` files `new_path`
/// is empty.
#[derive(Debug, Clone)]
pub struct FileDiff {
    /// Repo-relative path in the base commit.  Empty for Added files.
    pub old_path: String,
    /// Repo-relative path in the target commit.  Empty for Deleted files.
    pub new_path: String,
    /// How the file changed.
    pub status: DiffStatus,
    /// Line ranges in the **old** version that were removed or replaced.
    /// Used to identify functions affected by deletions.
    pub old_ranges: Vec<LineRange>,
    /// Line ranges in the **new** version that were added or replaced.
    /// Used to identify functions affected by additions/modifications.
    pub new_ranges: Vec<LineRange>,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Read-only snapshot of Git commit history keywords used solely to assess
/// whether historical risk-model validation data exists.
///
/// Never used inside the primary risk score because keyword matches cannot
/// establish causal links between an earlier change and a later fix/revert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalValidationScan {
    pub commits_inspected: usize,
    pub fix_keyword_commits: usize,
    pub revert_commits: usize,
    pub truncated: bool,
}

/// Inspect up to `max_commits` first-parent commits ending at `target_ref` for
/// fix/revert commit metadata without reading the working tree.
pub fn scan_historical_validation_signals(
    repo_path: &Path,
    target_ref: &str,
    max_commits: usize,
) -> Result<HistoricalValidationScan> {
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;
    let target_obj = repo
        .revparse_single(target_ref)
        .with_context(|| format!("Git ref '{target_ref}' does not exist in this repository"))?;
    let target_commit = target_obj
        .peel_to_commit()
        .with_context(|| format!("Git ref '{target_ref}' could not be peeled to a commit"))?;

    let mut current = Some(target_commit);
    let mut commits_inspected = 0usize;
    let mut fix_keyword_commits = 0usize;
    let mut revert_commits = 0usize;
    let mut truncated = false;

    while let Some(commit) = current {
        if commits_inspected >= max_commits {
            truncated = true;
            break;
        }
        commits_inspected += 1;
        let summary = commit.summary().unwrap_or("");
        let lower = summary.to_ascii_lowercase();
        if lower.starts_with("revert ") || lower.starts_with("revert\"") {
            revert_commits += 1;
        } else if lower.contains("hotfix")
            || lower.contains("bugfix")
            || lower.contains("regression")
            || contains_word(&lower, "fix")
            || contains_word(&lower, "fixed")
            || contains_word(&lower, "fixes")
            || contains_word(&lower, "bug")
        {
            fix_keyword_commits += 1;
        }
        current = if commit.parent_count() > 0 {
            commit.parent(0).ok()
        } else {
            None
        };
    }

    Ok(HistoricalValidationScan {
        commits_inspected,
        fix_keyword_commits,
        revert_commits,
        truncated,
    })
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| w == needle)
}

/// Open the repository at `repo_path` and diff `base_ref` against
/// `target_ref`.
///
/// Returns a `Vec<FileDiff>` sorted by (old_path, new_path) for stable
/// output.  Both text and binary files are visited; binary files will have
/// empty range lists (no meaningful line info is available for them).
///
/// # Errors
/// Returns an error if the repository cannot be opened, either ref cannot
/// be resolved, or the diff itself fails.
pub fn get_changed_files(
    repo_path: &Path,
    base_ref: &str,
    target_ref: &str,
) -> Result<Vec<FileDiff>> {
    // --- 1. Open the repository -------------------------------------------
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    // --- 2. Resolve both refs to trees ------------------------------------
    let base_tree = resolve_tree(&repo, base_ref)
        .with_context(|| format!("Could not resolve base ref '{base_ref}'"))?;

    let target_tree = resolve_tree(&repo, target_ref)
        .with_context(|| format!("Could not resolve target ref '{target_ref}'"))?;

    // --- 3. Configure the diff -------------------------------------------
    let mut diff_opts = DiffOptions::new();
    // No context lines — we only need the changed regions.
    diff_opts.context_lines(0);

    let mut diff = repo
        .diff_tree_to_tree(Some(&base_tree), Some(&target_tree), Some(&mut diff_opts))
        .context("Failed to compute diff between the two trees")?;

    // Enable rename detection so renames appear as Renamed rather than
    // a Delete + Add pair.  libgit2 uses a file-similarity heuristic
    // (default threshold: 50%).  find_similar must be called on the Diff
    // object after creation, not on DiffOptions.
    let mut find_opts = git2::DiffFindOptions::new();
    find_opts.renames(true);
    diff.find_similar(Some(&mut find_opts))
        .context("Failed to run rename detection on diff")?;

    // --- 4. Walk hunks and collect ranges --------------------------------
    // Key: (old_path, new_path).  Using BTreeMap gives stable iteration order.
    // We wrap in RefCell so the three closures passed to `diff.foreach` can
    // each mutably borrow the map — the borrow checker cannot prove they are
    // called non-concurrently, but libgit2 calls them sequentially.
    let file_map: RefCell<BTreeMap<(String, String), FileDiff>> = RefCell::new(BTreeMap::new());

    diff.foreach(
        // File callback: register each file with its status so that files
        // with no hunks (e.g. a file whose mode changed) still appear.
        &mut |delta, _progress| {
            let (old_path, new_path) = paths_from_delta(&delta);
            let status = status_from_delta(&delta);
            file_map
                .borrow_mut()
                .entry((old_path.clone(), new_path.clone()))
                .or_insert_with(|| FileDiff {
                    old_path,
                    new_path,
                    status,
                    old_ranges: Vec::new(),
                    new_ranges: Vec::new(),
                });
            true
        },
        // Binary callback: acknowledge binary files but add no ranges.
        Some(&mut |delta, _| {
            let (old_path, new_path) = paths_from_delta(&delta);
            let status = status_from_delta(&delta);
            file_map
                .borrow_mut()
                .entry((old_path.clone(), new_path.clone()))
                .or_insert_with(|| FileDiff {
                    old_path,
                    new_path,
                    status,
                    old_ranges: Vec::new(),
                    new_ranges: Vec::new(),
                });
            true
        }),
        // Hunk callback: collect old-side and new-side ranges separately.
        Some(&mut |delta, hunk| {
            let (old_path, new_path) = paths_from_delta(&delta);
            let mut map = file_map.borrow_mut();
            let entry = map
                .entry((old_path, new_path))
                .or_insert_with(|| unreachable!("hunk arrived before file callback"));

            // Old-side range: lines that were removed or replaced in base.
            // new_start/old_start are both 1-based in libgit2.
            if hunk.old_lines() > 0 {
                let start = hunk.old_start();
                let end = start + hunk.old_lines() - 1;
                entry.old_ranges.push(LineRange { start, end });
            }

            // New-side range: lines added or replacing old content in target.
            if hunk.new_lines() > 0 {
                let start = hunk.new_start();
                let end = start + hunk.new_lines() - 1;
                entry.new_ranges.push(LineRange { start, end });
            }

            true
        }),
        None, // line callback — not needed
    )
    .context("Failed to iterate diff hunks")?;

    Ok(file_map.into_inner().into_values().collect())
}

/// Read the raw UTF-8 text of a file at `file_path` from the tree
/// corresponding to `ref_name`.
///
/// This reads from git object storage, not the filesystem, so the result
/// is always the content as of that commit regardless of the working tree.
///
/// # Arguments
/// * `repo_path` – path to the repository root.
/// * `ref_name`  – Git reference whose tree to look up the file in.
/// * `file_path` – repo-relative, forward-slash path, e.g. `"src/lib.rs"`.
///
/// # Errors
/// Returns an error if the repository cannot be opened, the ref cannot be
/// resolved, the path is not found in the tree, the blob is binary, or the
/// content is not valid UTF-8.
pub fn read_blob(repo_path: &Path, ref_name: &str, file_path: &str) -> Result<String> {
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let tree = resolve_tree(&repo, ref_name)
        .with_context(|| format!("Could not resolve ref '{ref_name}'"))?;

    let entry = tree
        .get_path(Path::new(file_path))
        .with_context(|| format!("Path '{file_path}' not found in tree at '{ref_name}'"))?;

    let obj = entry
        .to_object(&repo)
        .with_context(|| format!("Could not load git object for '{file_path}'"))?;

    let blob = obj
        .as_blob()
        .with_context(|| format!("'{file_path}' is not a blob (unexpected git object type)"))?;

    if blob.is_binary() {
        bail!("'{file_path}' is a binary file; text analysis is not supported");
    }

    std::str::from_utf8(blob.content())
        .with_context(|| format!("'{file_path}' contains non-UTF-8 bytes"))
        .map(|s| s.to_owned())
}

/// Enumerate all eligible Rust source files present in the committed Git tree
/// at `ref_name`.
///
/// Returns a lexicographically sorted, deduplicated `Vec<String>` of
/// repo-relative, forward-slash-separated paths.
///
/// # Inclusion rules
/// A file is included when ALL of the following hold:
/// 1. It is a blob (regular file) in the commit tree.
/// 2. Its path ends with `.rs`.
/// 3. It is not the repository-root `build.rs` (path == `"build.rs"`).
/// 4. No component of its path is exactly one of `tests`, `examples`, or
///    `benches`.  The match is against path components, not substrings, so
///    `src/testing/parser.rs` and `src/example_utils.rs` are not excluded.
///
/// # Errors
/// Returns an error if the repository cannot be opened, `ref_name` cannot be
/// resolved, or tree traversal fails.  An empty `Vec` is returned (not an
/// error) when the tree contains no eligible `.rs` files.
pub fn list_rs_files(repo_path: &Path, ref_name: &str) -> Result<Vec<String>> {
    // --- 1. Open repository and resolve ref to a tree --------------------
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let tree = resolve_tree(&repo, ref_name)
        .with_context(|| format!("Could not resolve ref '{ref_name}' to a tree"))?;

    // --- 2. Walk the tree recursively ------------------------------------
    // `Tree::walk` visits every entry in pre-order. The callback receives the
    // directory prefix (e.g. "src/engine/") and the entry. We build the full
    // path as `format!("{prefix}{name}")` which gives a forward-slash path
    // relative to the repository root.
    let mut collected: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    tree.walk(git2::TreeWalkMode::PreOrder, |prefix, entry| {
        // Skip non-blob entries (sub-trees, commits, tags).
        if entry.kind() != Some(git2::ObjectType::Blob) {
            return git2::TreeWalkResult::Ok;
        }

        let name = match entry.name() {
            Some(n) => n,
            None => return git2::TreeWalkResult::Ok,
        };

        // Build forward-slash repo-relative path.
        let path = format!("{}{}", prefix, name);

        // Must end with ".rs".
        if !path.ends_with(".rs") {
            return git2::TreeWalkResult::Ok;
        }

        // Exclude repo-root build.rs only (path == "build.rs").
        if path == "build.rs" {
            return git2::TreeWalkResult::Ok;
        }

        // Exclude any path that has a component exactly equal to
        // "tests", "examples", or "benches".
        // We split on "/" because libgit2 always produces forward-slash prefixes.
        if path_has_excluded_component(&path) {
            return git2::TreeWalkResult::Ok;
        }

        collected.insert(path);
        git2::TreeWalkResult::Ok
    })
    .with_context(|| format!("Failed to walk tree at '{ref_name}'"))?;

    // BTreeSet iteration is already sorted; collect into Vec.
    Ok(collected.into_iter().collect())
}

/// Default lookback window (days) for deterministic file-level churn scans.
pub const DEFAULT_CHURN_WINDOW_DAYS: u32 = 90;

/// Default maximum number of commits inspected during a churn scan.
pub const DEFAULT_CHURN_MAX_COMMITS: usize = 500;

/// Completeness status of a file-level Git churn report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChurnStatus {
    /// Complete first-parent scan covering the requested window.
    Complete,
    /// Traversal stopped early at `max_commits` or a shallow history boundary.
    Partial,
    /// Insufficient history (e.g. single-commit repository) to report churn reliably.
    InsufficientHistory,
}

/// Deterministic file-level commit churn report anchored to a target commit.
///
/// Counts distinct commits touching each requested file within
/// `[target_timestamp - window_days * 86_400, target_timestamp]` along the
/// target commit's first-parent history.
///
/// # Limitations
/// - File-level only (no function-level historical identity).
/// - Does not follow file renames across commits; a rename starts fresh history
///   at the destination path.
/// - First-parent traversal does not expand individual side-branch commits
///   merged via merge commits.
/// - When `max_commits` is reached or the repository is shallow, the report is
///   marked `ChurnStatus::Partial` rather than claiming complete coverage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChurnReport {
    /// Resolved OID of `target_ref` peeled to a commit.
    pub target_commit_oid: String,
    /// Target commit timestamp in UTC Unix seconds.
    pub target_timestamp: i64,
    /// Requested lookback window in days.
    pub window_days: u32,
    /// Configured upper bound on inspected commits.
    pub max_commits: usize,
    /// Total number of first-parent commits visited (including the target commit,
    /// out-of-window commits, and future-dated commits) up to `max_commits`.
    pub commits_inspected: usize,
    /// True if `max_commits` or a shallow boundary truncated the window.
    pub truncated_by_limit: bool,
    /// True if the repository is a shallow clone.
    pub is_shallow: bool,
    /// Completeness status of the report.
    pub status: ChurnStatus,
    /// Distinct commit counts per requested file, or `None` when evidence is
    /// unavailable/insufficient (never invents zero counts for missing history).
    pub file_commit_counts: Option<BTreeMap<String, usize>>,
}

/// Enumerate all committed Rust test files under any `tests/` directory at
/// `ref_name`.
///
/// Returns a lexicographically sorted, deduplicated `Vec<String>` of
/// repo-relative, forward-slash-separated paths.
///
/// Reads strictly from the committed Git tree — never from the working tree.
/// Does not alter `list_rs_files()`.
pub fn list_test_rs_files(repo_path: &Path, ref_name: &str) -> Result<Vec<String>> {
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let tree = resolve_tree(&repo, ref_name)
        .with_context(|| format!("Could not resolve ref '{ref_name}' to a tree"))?;

    let mut collected: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    tree.walk(git2::TreeWalkMode::PreOrder, |prefix, entry| {
        if entry.kind() != Some(git2::ObjectType::Blob) {
            return git2::TreeWalkResult::Ok;
        }

        let name = match entry.name() {
            Some(n) => n,
            None => return git2::TreeWalkResult::Ok,
        };

        let path = format!("{prefix}{name}");
        if path.ends_with(".rs") && path_is_under_tests_dir(&path) {
            collected.insert(path);
        }

        git2::TreeWalkResult::Ok
    })
    .with_context(|| format!("Failed to walk tree at '{ref_name}'"))?;

    Ok(collected.into_iter().collect())
}

/// Returns `true` if `path` has a JavaScript/TypeScript source extension
/// supported by `lang_js` (`.js`, `.jsx`, `.mjs`, `.cjs`, `.ts`, `.tsx`,
/// `.mts`, `.cts`), excluding TypeScript declaration files (`.d.ts`, `.d.mts`,
/// `.d.cts`) which carry no runtime function bodies.
pub fn is_js_ts_source_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".d.ts") || lower.ends_with(".d.mts") || lower.ends_with(".d.cts") {
        return false;
    }
    lower.ends_with(".js")
        || lower.ends_with(".jsx")
        || lower.ends_with(".mjs")
        || lower.ends_with(".cjs")
        || lower.ends_with(".ts")
        || lower.ends_with(".tsx")
        || lower.ends_with(".mts")
        || lower.ends_with(".cts")
}

/// Returns `true` if `path` looks like a JS/TS automated test file
/// (`__tests__/` directory component or `.test.<ext>` / `.spec.<ext>` suffix).
pub fn is_js_ts_test_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.split('/').any(|seg| seg == "__tests__") {
        return true;
    }
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    for ext in [".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts"] {
        if let Some(stem) = file_name.strip_suffix(ext)
            && (stem.ends_with(".test") || stem.ends_with(".spec"))
        {
            return true;
        }
    }
    false
}

fn js_ts_path_has_excluded_component(path: &str) -> bool {
    path.split('/').any(|seg| {
        matches!(
            seg,
            "node_modules" | "dist" | "build" | ".next" | "coverage" | "__tests__"
        )
    })
}

/// Enumerate committed JS/JSX/TS/TSX source files eligible for dependency
/// graph construction at `ref_name`.
///
/// Reads strictly from the committed Git tree. Excludes dependency/build
/// directories (`node_modules`, `dist`, `build`, `.next`, `coverage`),
/// `__tests__/`, `*.test.*`, `*.spec.*`, and `*.d.ts` declaration files.
pub fn list_js_ts_files(repo_path: &Path, ref_name: &str) -> Result<Vec<String>> {
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let tree = resolve_tree(&repo, ref_name)
        .with_context(|| format!("Could not resolve ref '{ref_name}' to a tree"))?;

    let mut collected: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    tree.walk(git2::TreeWalkMode::PreOrder, |prefix, entry| {
        if entry.kind() != Some(git2::ObjectType::Blob) {
            return git2::TreeWalkResult::Ok;
        }
        let Some(name) = entry.name() else {
            return git2::TreeWalkResult::Ok;
        };
        let path = format!("{prefix}{name}");
        if is_js_ts_source_path(&path)
            && !js_ts_path_has_excluded_component(&path)
            && !is_js_ts_test_path(&path)
        {
            collected.insert(path);
        }
        git2::TreeWalkResult::Ok
    })
    .with_context(|| format!("Failed to walk tree at '{ref_name}'"))?;

    Ok(collected.into_iter().collect())
}

/// Enumerate committed JS/TS test files (`__tests__/`, `*.test.*`, `*.spec.*`)
/// at `ref_name` without adding them to the production dependency graph.
pub fn list_js_ts_test_files(repo_path: &Path, ref_name: &str) -> Result<Vec<String>> {
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let tree = resolve_tree(&repo, ref_name)
        .with_context(|| format!("Could not resolve ref '{ref_name}' to a tree"))?;

    let mut collected: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    tree.walk(git2::TreeWalkMode::PreOrder, |prefix, entry| {
        if entry.kind() != Some(git2::ObjectType::Blob) {
            return git2::TreeWalkResult::Ok;
        }
        let Some(name) = entry.name() else {
            return git2::TreeWalkResult::Ok;
        };
        let path = format!("{prefix}{name}");
        if is_js_ts_source_path(&path)
            && !path.split('/').any(|seg| {
                matches!(
                    seg,
                    "node_modules" | "dist" | "build" | ".next" | "coverage"
                )
            })
            && is_js_ts_test_path(&path)
        {
            collected.insert(path);
        }
        git2::TreeWalkResult::Ok
    })
    .with_context(|| format!("Failed to walk tree at '{ref_name}'"))?;

    Ok(collected.into_iter().collect())
}

/// Enumerate all repo-relative blob paths at `ref_name` (used to detect
/// project roots such as `package.json` cleanly from the committed tree).
pub fn list_files_named(
    repo_path: &Path,
    ref_name: &str,
    target_name: &str,
) -> Result<Vec<String>> {
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let tree = resolve_tree(&repo, ref_name)
        .with_context(|| format!("Could not resolve ref '{ref_name}' to a tree"))?;

    let mut collected: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    tree.walk(git2::TreeWalkMode::PreOrder, |prefix, entry| {
        if entry.kind() != Some(git2::ObjectType::Blob) {
            return git2::TreeWalkResult::Ok;
        }
        let Some(name) = entry.name() else {
            return git2::TreeWalkResult::Ok;
        };
        if name == target_name {
            let path = format!("{prefix}{name}");
            if !path.split('/').any(|seg| seg == "node_modules") {
                collected.insert(path);
            }
        }
        git2::TreeWalkResult::Ok
    })
    .with_context(|| format!("Failed to walk tree at '{ref_name}'"))?;

    Ok(collected.into_iter().collect())
}

/// Enumerate committed `tsconfig.json`, `tsconfig.*.json`, and `jsconfig.json`
/// files outside dependency/build directories for conservative alias resolution.
pub fn list_js_config_files(repo_path: &Path, ref_name: &str) -> Result<Vec<String>> {
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let tree = resolve_tree(&repo, ref_name)
        .with_context(|| format!("Could not resolve ref '{ref_name}' to a tree"))?;

    let mut collected: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    tree.walk(git2::TreeWalkMode::PreOrder, |prefix, entry| {
        if entry.kind() != Some(git2::ObjectType::Blob) {
            return git2::TreeWalkResult::Ok;
        }
        let Some(name) = entry.name() else {
            return git2::TreeWalkResult::Ok;
        };
        let lower = name.to_ascii_lowercase();
        let is_cfg = lower == "tsconfig.json"
            || lower == "jsconfig.json"
            || (lower.starts_with("tsconfig.") && lower.ends_with(".json"));
        if is_cfg {
            let path = format!("{prefix}{name}");
            if !js_ts_path_has_excluded_component(&path) {
                collected.insert(path);
            }
        }
        git2::TreeWalkResult::Ok
    })
    .with_context(|| format!("Failed to walk tree at '{ref_name}'"))?;

    Ok(collected.into_iter().collect())
}

/// Compute deterministic file-level commit churn for `target_files` anchored
/// to `target_ref`'s commit timestamp.
///
/// Reuses a single `git2::Repository` handle across the entire walk and reads
/// strictly from committed Git trees.
pub fn compute_file_churn(
    repo_path: &Path,
    target_ref: &str,
    target_files: &[String],
    window_days: u32,
    max_commits: usize,
) -> Result<FileChurnReport> {
    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let target_obj = repo
        .revparse_single(target_ref)
        .with_context(|| format!("Git ref '{target_ref}' does not exist in this repository"))?;
    let target_commit = target_obj
        .peel_to_commit()
        .with_context(|| format!("Git ref '{target_ref}' could not be peeled to a commit"))?;

    let target_commit_oid = target_commit.id().to_string();
    let target_timestamp = target_commit.time().seconds();
    let window_secs = i64::from(window_days).saturating_mul(86_400);
    let window_start = target_timestamp.saturating_sub(window_secs);
    let is_shallow = repo.is_shallow();

    let requested: std::collections::BTreeSet<String> = target_files.iter().cloned().collect();

    if max_commits == 0 {
        return Ok(FileChurnReport {
            target_commit_oid,
            target_timestamp,
            window_days,
            max_commits,
            commits_inspected: 0,
            truncated_by_limit: true,
            is_shallow,
            status: ChurnStatus::Partial,
            file_commit_counts: None,
        });
    }

    let mut counts: BTreeMap<String, usize> = requested.iter().map(|f| (f.clone(), 0)).collect();

    let mut revwalk = repo
        .revwalk()
        .context("Failed to initialize Git revision walker")?;
    revwalk
        .set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
        .context("Failed to configure revision walker sorting")?;
    revwalk
        .simplify_first_parent()
        .context("Failed to enable first-parent revision walking")?;
    revwalk
        .push(target_commit.id())
        .with_context(|| format!("Failed to seed revwalk at '{target_ref}'"))?;

    let mut commits_inspected: usize = 0;
    let mut truncated_by_limit = false;
    let mut reached_true_root = false;

    for oid_res in revwalk {
        if commits_inspected >= max_commits {
            // Another first-parent commit exists beyond the inspection limit.
            truncated_by_limit = true;
            break;
        }

        let oid = oid_res.context("Failed to read commit OID during churn walk")?;
        let commit = repo
            .find_commit(oid)
            .with_context(|| format!("Failed to load commit '{oid}'"))?;
        commits_inspected += 1;

        if commit.parent_count() == 0 && !is_shallow {
            reached_true_root = true;
        }

        let commit_ts = commit.time().seconds();
        // Do not break early on older timestamps: an ancestor commit can carry
        // a newer timestamp (clock skew, rebase, or cherry-pick). Only count
        // commits that fall inside [window_start, target_timestamp].
        if commit_ts < window_start || commit_ts > target_timestamp {
            continue;
        }

        if !requested.is_empty() {
            let commit_tree = commit
                .tree()
                .with_context(|| format!("Failed to load tree for commit '{oid}'"))?;
            let parent_tree = if commit.parent_count() > 0 {
                Some(
                    commit
                        .parent(0)
                        .with_context(|| format!("Failed to load first parent of '{oid}'"))?
                        .tree()
                        .with_context(|| {
                            format!("Failed to load tree for first parent of '{oid}'")
                        })?,
                )
            } else {
                None
            };

            let diff = repo
                .diff_tree_to_tree(parent_tree.as_ref(), Some(&commit_tree), None)
                .with_context(|| format!("Failed to diff commit '{oid}' against parent"))?;

            let touched: RefCell<std::collections::BTreeSet<String>> =
                RefCell::new(std::collections::BTreeSet::new());

            diff.foreach(
                &mut |delta, _progress| {
                    let (old_path, new_path) = paths_from_delta(&delta);
                    let mut set = touched.borrow_mut();
                    if !old_path.is_empty() && requested.contains(&old_path) {
                        set.insert(old_path);
                    }
                    if !new_path.is_empty() && requested.contains(&new_path) {
                        set.insert(new_path);
                    }
                    true
                },
                None,
                None,
                None,
            )
            .with_context(|| format!("Failed to iterate diff deltas for commit '{oid}'"))?;

            for path in touched.into_inner() {
                if let Some(count) = counts.get_mut(&path) {
                    *count += 1;
                }
            }
        }
    }

    if is_shallow {
        // A shallow repository cannot prove complete first-parent history,
        // even if an older timestamp was encountered before the boundary.
        truncated_by_limit = true;
    }

    let (status, file_commit_counts) = if truncated_by_limit || !reached_true_root {
        let counts_opt = if commits_inspected == 0 {
            None
        } else {
            Some(counts)
        };
        (ChurnStatus::Partial, counts_opt)
    } else {
        (ChurnStatus::Complete, Some(counts))
    };

    Ok(FileChurnReport {
        target_commit_oid,
        target_timestamp,
        window_days,
        max_commits,
        commits_inspected,
        truncated_by_limit,
        is_shallow,
        status,
        file_commit_counts,
    })
}

/// Returns `true` if any directory component (excluding the filename) is
/// exactly `"tests"`.
fn path_is_under_tests_dir(path: &str) -> bool {
    path.split('/').rev().skip(1).any(|c| c == "tests")
}

/// Returns `true` if any `/`-separated component of `path` is exactly one of
/// the excluded directory names: `tests`, `examples`, or `benches`.
///
/// Component matching is exact, not substring.  `src/testing/x.rs` does not
/// match because `testing` ≠ `tests`.
fn path_has_excluded_component(path: &str) -> bool {
    path.split('/')
        .any(|component| matches!(component, "tests" | "examples" | "benches"))
}

// ---------------------------------------------------------------------------
// Repository discovery & commit history (pure git2, read-only)
// ---------------------------------------------------------------------------

/// Default number of recent commits returned by [`discover_repository`].
pub const DEFAULT_DISCOVERY_COMMIT_LIMIT: usize = 30;

/// Maximum allowed commit count requested from [`discover_repository`].
pub const MAX_DISCOVERY_COMMIT_LIMIT: usize = 200;

/// Metadata for a single Git commit discovered from a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInfo {
    pub hash: String,
    pub short_hash: String,
    pub summary: String,
    pub author: String,
    /// Commit timestamp in seconds since Unix epoch.
    pub timestamp: i64,
    pub parent_hashes: Vec<String>,
    pub is_merge: bool,
    pub is_initial: bool,
}

/// Metadata for a local Git branch discovered from a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchInfo {
    pub name: String,
    pub is_head: bool,
    pub head_hash: String,
    pub head_short_hash: String,
    pub head_summary: String,
    pub parent_hash: Option<String>,
    pub parent_short_hash: Option<String>,
    pub parent_summary: Option<String>,
}

/// Automatic default comparison suggestion derived from HEAD and its first parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedComparison {
    pub base_hash: String,
    pub base_short_hash: String,
    pub base_summary: String,
    pub target_hash: String,
    pub target_short_hash: String,
    pub target_summary: String,
    pub label: String,
    pub is_merge_commit: bool,
}

/// Read-only snapshot of a local Git repository's current state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoDiscovery {
    pub repo_name: String,
    pub repo_path: String,
    pub is_empty: bool,
    pub current_branch: Option<String>,
    pub detached_head: bool,
    pub head_commit: Option<CommitInfo>,
    pub branches: Vec<BranchInfo>,
    pub recent_commits: Vec<CommitInfo>,
    pub working_tree_dirty: bool,
    pub working_tree_changed_count: usize,
    pub suggested_comparison: Option<SuggestedComparison>,
    pub warnings: Vec<String>,
}

fn commit_to_info(commit: &git2::Commit<'_>) -> CommitInfo {
    let hash = commit.id().to_string();
    let short_hash = hash.chars().take(7).collect();
    let summary = commit.summary().unwrap_or("(no message)").to_string();
    let author = commit.author().name().unwrap_or("Unknown").to_string();
    let timestamp = commit.time().seconds();
    let parent_hashes: Vec<String> = commit.parent_ids().map(|id| id.to_string()).collect();
    let is_merge = parent_hashes.len() > 1;
    let is_initial = parent_hashes.is_empty();

    CommitInfo {
        hash,
        short_hash,
        summary,
        author,
        timestamp,
        parent_hashes,
        is_merge,
        is_initial,
    }
}

/// Inspect a local Git repository without mutating state or shelling out to `git`.
///
/// Discovers the current branch / detached HEAD, HEAD commit, local branches,
/// recent commit history (up to `max_commits`, clamped to
/// `1..=MAX_DISCOVERY_COMMIT_LIMIT`), working-tree dirtiness, and an honest
/// default comparison (`first parent → HEAD` when available).
pub fn discover_repository(repo_path: &Path, max_commits: usize) -> Result<RepoDiscovery> {
    let raw_str = repo_path.to_string_lossy();
    if raw_str.trim().is_empty() {
        bail!("Could not open Git repository: path must not be empty");
    }
    if raw_str.chars().any(char::is_control) {
        bail!("Could not open Git repository: path must not contain control characters");
    }
    if !repo_path.exists() {
        bail!(
            "Could not open Git repository: path does not exist: {}",
            repo_path.display()
        );
    }
    if !repo_path.is_dir() {
        bail!(
            "Could not open Git repository: path is not a directory: {}",
            repo_path.display()
        );
    }

    let repo = Repository::open(repo_path)
        .with_context(|| format!("Could not open Git repository at {}", repo_path.display()))?;

    let display_path = repo
        .workdir()
        .unwrap_or_else(|| repo.path())
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_string();
    let repo_name = Path::new(&display_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| display_path.clone());

    let mut warnings: Vec<String> = Vec::new();

    // Working-tree status (ignored files excluded; bare repos report clean).
    let (working_tree_dirty, working_tree_changed_count) = if repo.is_bare() {
        (false, 0)
    } else {
        let mut status_opts = git2::StatusOptions::new();
        status_opts
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(false)
            .exclude_submodules(true);
        match repo.statuses(Some(&mut status_opts)) {
            Ok(statuses) => {
                let count = statuses.len();
                (count > 0, count)
            }
            Err(_) => (false, 0),
        }
    };

    if working_tree_dirty {
        warnings.push(format!(
            "Working tree has {working_tree_changed_count} uncommitted change(s). ChangeLens analyzes committed snapshots only."
        ));
    }

    let is_empty = repo.is_empty().unwrap_or(false) || repo.head().is_err();
    let detached_head = !is_empty && repo.head_detached().unwrap_or(false);

    if is_empty {
        warnings.push(
            "Repository is empty (no commits yet). Create a commit to enable analysis.".to_string(),
        );
        return Ok(RepoDiscovery {
            repo_name,
            repo_path: display_path,
            is_empty: true,
            current_branch: None,
            detached_head: false,
            head_commit: None,
            branches: Vec::new(),
            recent_commits: Vec::new(),
            working_tree_dirty,
            working_tree_changed_count,
            suggested_comparison: None,
            warnings,
        });
    }

    let head = repo
        .head()
        .with_context(|| format!("Failed to read HEAD for {}", repo_path.display()))?;
    let current_branch = if detached_head {
        warnings.push("Repository is in detached HEAD state.".to_string());
        None
    } else if head.is_branch() {
        head.shorthand().map(str::to_string)
    } else {
        None
    };

    let head_obj = head
        .peel_to_commit()
        .with_context(|| format!("Failed to peel HEAD to a commit in {}", repo_path.display()))?;
    let head_commit = commit_to_info(&head_obj);

    let suggested_comparison = if head_obj.parent_count() > 0 {
        let parent = head_obj
            .parent(0)
            .with_context(|| "Failed to read first parent of HEAD commit")?;
        let parent_info = commit_to_info(&parent);
        if head_commit.is_merge {
            warnings.push(
                "HEAD is a merge commit. Default comparison uses its first parent → HEAD."
                    .to_string(),
            );
        }
        Some(SuggestedComparison {
            base_hash: parent_info.hash,
            base_short_hash: parent_info.short_hash,
            base_summary: parent_info.summary,
            target_hash: head_commit.hash.clone(),
            target_short_hash: head_commit.short_hash.clone(),
            target_summary: head_commit.summary.clone(),
            label: if head_commit.is_merge {
                "First Parent → Merge HEAD".to_string()
            } else {
                "Previous Commit → Current HEAD".to_string()
            },
            is_merge_commit: head_commit.is_merge,
        })
    } else {
        warnings.push(
            "HEAD is the initial commit and has no parent commit to compare against automatically."
                .to_string(),
        );
        None
    };

    // Local branches sorted deterministically by branch name.
    let mut branches: Vec<BranchInfo> = Vec::new();
    if let Ok(branch_iter) = repo.branches(Some(git2::BranchType::Local)) {
        for item in branch_iter.flatten() {
            let (branch, _) = item;
            let Ok(Some(name)) = branch.name() else {
                continue;
            };
            let is_head = branch.is_head();
            let Ok(commit) = branch.get().peel_to_commit() else {
                continue;
            };
            let info = commit_to_info(&commit);
            let (parent_hash, parent_short_hash, parent_summary) = if commit.parent_count() > 0 {
                if let Ok(p) = commit.parent(0) {
                    let pi = commit_to_info(&p);
                    (Some(pi.hash), Some(pi.short_hash), Some(pi.summary))
                } else {
                    (None, None, None)
                }
            } else {
                (None, None, None)
            };
            branches.push(BranchInfo {
                name: name.to_string(),
                is_head,
                head_hash: info.hash,
                head_short_hash: info.short_hash,
                head_summary: info.summary,
                parent_hash,
                parent_short_hash,
                parent_summary,
            });
        }
    }
    branches.sort_by(|a, b| a.name.cmp(&b.name));

    // Recent commits reachable from HEAD (deterministic topological + time order).
    let limit = max_commits.clamp(1, MAX_DISCOVERY_COMMIT_LIMIT);
    let mut revwalk = repo
        .revwalk()
        .context("Failed to initialize Git revision walker")?;
    revwalk
        .set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
        .context("Failed to configure revision walk sorting")?;
    revwalk
        .push(head_obj.id())
        .context("Failed to start revision walk at HEAD")?;

    let mut recent_commits: Vec<CommitInfo> = Vec::new();
    for oid_res in revwalk {
        if recent_commits.len() >= limit {
            break;
        }
        let oid = match oid_res {
            Ok(id) => id,
            Err(_) => continue,
        };
        if let Ok(commit) = repo.find_commit(oid) {
            recent_commits.push(commit_to_info(&commit));
        }
    }

    Ok(RepoDiscovery {
        repo_name,
        repo_path: display_path,
        is_empty: false,
        current_branch,
        detached_head,
        head_commit: Some(head_commit),
        branches,
        recent_commits,
        working_tree_dirty,
        working_tree_changed_count,
        suggested_comparison,
        warnings,
    })
}

// ---------------------------------------------------------------------------
// Private helpers
// ---------------------------------------------------------------------------

/// Resolve a ref string to a `git2::Tree`.
fn resolve_tree<'repo>(repo: &'repo Repository, refname: &str) -> Result<git2::Tree<'repo>> {
    let obj = repo
        .revparse_single(refname)
        .with_context(|| format!("Git ref '{refname}' does not exist in this repository"))?;

    obj.peel_to_tree()
        .with_context(|| format!("Git ref '{refname}' could not be peeled to a tree"))
}

/// Extract (old_path, new_path) from a diff delta as forward-slash strings.
fn paths_from_delta(delta: &DiffDelta<'_>) -> (String, String) {
    let old = delta
        .old_file()
        .path()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    let new = delta
        .new_file()
        .path()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    (old, new)
}

/// Map a libgit2 `DiffDelta` status to our `DiffStatus`.
fn status_from_delta(delta: &DiffDelta<'_>) -> DiffStatus {
    use git2::Delta;
    match delta.status() {
        Delta::Added | Delta::Untracked => DiffStatus::Added,
        Delta::Deleted => DiffStatus::Deleted,
        Delta::Renamed | Delta::Copied => DiffStatus::Renamed,
        _ => DiffStatus::Modified,
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    // -----------------------------------------------------------------------
    // Helpers shared by integration tests
    // -----------------------------------------------------------------------

    /// Create a temporary Git repository, returning (repo, repo_path).
    fn make_repo() -> (git2::Repository, PathBuf) {
        let dir = tempfile::tempdir().expect("failed to create temp dir");
        let repo = git2::Repository::init(dir.path()).expect("failed to init repo");

        // Configure identity so commits work without a global git config.
        let mut config = repo.config().unwrap();
        config.set_str("user.name", "Test").unwrap();
        config.set_str("user.email", "test@test.com").unwrap();

        // We keep `dir` alive by converting it into a persistent path.
        // `keep()` prevents tempfile from deleting the directory on drop.
        let path = dir.keep();
        (repo, path)
    }

    /// Write a file, stage it, and return the path.
    fn write_file(repo: &git2::Repository, root: &Path, name: &str, content: &str) {
        let path = root.join(name);
        // Create parent dirs if needed.
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, content).unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new(name)).unwrap();
        index.write().unwrap();
    }

    /// Commit the current index and return the commit OID.
    fn commit(repo: &git2::Repository, message: &str) -> git2::Oid {
        let sig = repo.signature().unwrap();
        let tree_oid = repo.index().unwrap().write_tree().unwrap();
        let tree = repo.find_tree(tree_oid).unwrap();
        let parent_commits: Vec<git2::Commit> = repo
            .head()
            .ok()
            .and_then(|h| h.peel_to_commit().ok())
            .map(|c| vec![c])
            .unwrap_or_default();
        let parent_refs: Vec<&git2::Commit> = parent_commits.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parent_refs)
            .unwrap()
    }

    // -----------------------------------------------------------------------
    // Unit tests (value types)
    // -----------------------------------------------------------------------

    #[test]
    fn line_range_equality() {
        let a = LineRange { start: 10, end: 20 };
        let b = LineRange { start: 10, end: 20 };
        let c = LineRange { start: 10, end: 21 };
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn invalid_repo_path_returns_error() {
        let result = get_changed_files(Path::new("C:\\this\\does\\not\\exist"), "HEAD~1", "HEAD");
        assert!(result.is_err());
        let msg = format!("{:#}", result.unwrap_err());
        assert!(msg.contains("Git repository"), "unexpected error: {msg}");
    }

    // -----------------------------------------------------------------------
    // Integration tests — real commits, real diffs
    // -----------------------------------------------------------------------

    /// A file added in commit 2 appears with DiffStatus::Added, non-empty
    /// new_ranges, and empty old_ranges.
    #[test]
    fn added_file_has_new_ranges_only() {
        let (repo, root) = make_repo();

        // Commit 1: unrelated file so the repo has a first commit.
        write_file(&repo, &root, "other.rs", "fn placeholder() {}\n");
        commit(&repo, "initial");

        // Commit 2: add src/lib.rs.
        write_file(
            &repo,
            &root,
            "src/lib.rs",
            "fn hello() {\n    println!(\"hi\");\n}\n",
        );
        commit(&repo, "add lib");

        let diffs = get_changed_files(&root, "HEAD~1", "HEAD").unwrap();
        let entry = diffs.iter().find(|d| d.new_path == "src/lib.rs").unwrap();

        assert_eq!(entry.status, DiffStatus::Added);
        assert!(
            !entry.new_ranges.is_empty(),
            "added file must have new_ranges"
        );
        assert!(
            entry.old_ranges.is_empty(),
            "added file must have no old_ranges"
        );
    }

    /// A deleted file appears with DiffStatus::Deleted, non-empty old_ranges,
    /// and empty new_ranges.
    #[test]
    fn deleted_file_has_old_ranges_only() {
        let (repo, root) = make_repo();

        write_file(
            &repo,
            &root,
            "bye.rs",
            "fn goodbye() {\n    println!(\"bye\");\n}\n",
        );
        commit(&repo, "add bye");

        // Delete the file.
        std::fs::remove_file(root.join("bye.rs")).unwrap();
        let mut index = repo.index().unwrap();
        index.remove_path(Path::new("bye.rs")).unwrap();
        index.write().unwrap();
        commit(&repo, "delete bye");

        let diffs = get_changed_files(&root, "HEAD~1", "HEAD").unwrap();
        let entry = diffs.iter().find(|d| d.old_path == "bye.rs").unwrap();

        assert_eq!(entry.status, DiffStatus::Deleted);
        assert!(
            !entry.old_ranges.is_empty(),
            "deleted file must have old_ranges"
        );
        assert!(
            entry.new_ranges.is_empty(),
            "deleted file must have no new_ranges"
        );
    }

    /// A modified file appears with DiffStatus::Modified and ranges on both
    /// sides.
    #[test]
    fn modified_file_has_both_ranges() {
        let (repo, root) = make_repo();

        write_file(
            &repo,
            &root,
            "calc.rs",
            "fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
        );
        commit(&repo, "initial calc");

        write_file(
            &repo,
            &root,
            "calc.rs",
            "fn add(a: i32, b: i32) -> i32 {\n    a + b + 1\n}\n",
        );
        commit(&repo, "tweak add");

        let diffs = get_changed_files(&root, "HEAD~1", "HEAD").unwrap();
        let entry = diffs.iter().find(|d| d.new_path == "calc.rs").unwrap();

        assert_eq!(entry.status, DiffStatus::Modified);
        assert!(!entry.old_ranges.is_empty());
        assert!(!entry.new_ranges.is_empty());
    }

    /// A deletion-only change inside a function (remove a line from the body)
    /// must still produce old_ranges so the function can be identified.
    #[test]
    fn deletion_only_change_captures_old_ranges() {
        let (repo, root) = make_repo();

        write_file(
            &repo,
            &root,
            "foo.rs",
            "fn foo() {\n    let x = 1;\n    let y = 2;\n    println!(\"{}\", x + y);\n}\n",
        );
        commit(&repo, "initial foo");

        // Remove the `let y = 2;` line — a pure deletion.
        write_file(
            &repo,
            &root,
            "foo.rs",
            "fn foo() {\n    let x = 1;\n    println!(\"{}\", x + y);\n}\n",
        );
        commit(&repo, "delete line in foo");

        let diffs = get_changed_files(&root, "HEAD~1", "HEAD").unwrap();
        let entry = diffs.iter().find(|d| d.new_path == "foo.rs").unwrap();

        assert!(
            !entry.old_ranges.is_empty(),
            "deletion-only change must produce old_ranges: {entry:?}"
        );
    }

    /// A renamed file appears with DiffStatus::Renamed, old_path set to the
    /// original name, and new_path set to the destination name.
    #[test]
    fn renamed_file_carries_both_paths() {
        let (repo, root) = make_repo();

        write_file(&repo, &root, "old_name.rs", "fn hello() {}\n");
        commit(&repo, "add file");

        // Rename: remove old entry, add new entry with same content.
        let old_abs = root.join("old_name.rs");
        let new_abs = root.join("new_name.rs");
        std::fs::rename(&old_abs, &new_abs).unwrap();
        let mut index = repo.index().unwrap();
        index.remove_path(Path::new("old_name.rs")).unwrap();
        index.add_path(Path::new("new_name.rs")).unwrap();
        index.write().unwrap();
        commit(&repo, "rename file");

        let diffs = get_changed_files(&root, "HEAD~1", "HEAD").unwrap();
        let entry = diffs
            .iter()
            .find(|d| d.old_path == "old_name.rs" || d.new_path == "new_name.rs")
            .expect("renamed file should appear in diff");

        assert_eq!(entry.status, DiffStatus::Renamed, "expected Renamed status");
        assert_eq!(entry.old_path, "old_name.rs");
        assert_eq!(entry.new_path, "new_name.rs");
    }

    /// read_blob retrieves content from a git commit object, not the
    /// filesystem.  We verify by modifying the working tree after committing
    /// and confirming that read_blob still returns the committed content.
    #[test]
    fn read_blob_reads_from_commit_not_working_tree() {
        let (repo, root) = make_repo();

        write_file(&repo, &root, "stable.rs", "fn committed() {}\n");
        commit(&repo, "add stable");

        // Modify the working tree without committing.
        std::fs::write(root.join("stable.rs"), "fn modified_on_disk() {}\n").unwrap();

        // read_blob should still see the committed version.
        let content = read_blob(&root, "HEAD", "stable.rs").unwrap();
        assert!(
            content.contains("fn committed"),
            "read_blob returned working-tree content instead of committed: {content:?}"
        );
        assert!(
            !content.contains("fn modified_on_disk"),
            "read_blob should not see uncommitted changes"
        );
    }

    /// Output ordering is stable: running against the same two commits
    /// twice must yield the same file sequence.
    #[test]
    fn output_ordering_is_stable() {
        let (repo, root) = make_repo();

        // Add three files in one commit, change all three in the next.
        write_file(&repo, &root, "aaa.rs", "fn a() {}\n");
        write_file(&repo, &root, "bbb.rs", "fn b() {}\n");
        write_file(&repo, &root, "ccc.rs", "fn c() {}\n");
        commit(&repo, "initial");

        write_file(&repo, &root, "aaa.rs", "fn a() { let _x = 1; }\n");
        write_file(&repo, &root, "bbb.rs", "fn b() { let _x = 2; }\n");
        write_file(&repo, &root, "ccc.rs", "fn c() { let _x = 3; }\n");
        commit(&repo, "modify all");

        let run1: Vec<String> = get_changed_files(&root, "HEAD~1", "HEAD")
            .unwrap()
            .iter()
            .map(|d| d.new_path.clone())
            .collect();

        let run2: Vec<String> = get_changed_files(&root, "HEAD~1", "HEAD")
            .unwrap()
            .iter()
            .map(|d| d.new_path.clone())
            .collect();

        assert_eq!(run1, run2, "file order must be stable across runs");
        assert_eq!(run1, vec!["aaa.rs", "bbb.rs", "ccc.rs"]);
    }

    /// Analysis result is independent of the working tree.
    /// A file modified on disk between commits must still be analysed using
    /// the committed version.
    #[test]
    fn analysis_independent_of_working_tree() {
        let (repo, root) = make_repo();

        write_file(&repo, &root, "work.rs", "fn original() {}\n");
        commit(&repo, "original");

        write_file(&repo, &root, "work.rs", "fn revised() {}\n");
        commit(&repo, "revised");

        // Now dirty the working tree.
        std::fs::write(root.join("work.rs"), "fn dirty() {}\n").unwrap();

        // The diff between HEAD~1 and HEAD must still show "revised" vs
        // "original", not "dirty".
        let old_content = read_blob(&root, "HEAD~1", "work.rs").unwrap();
        let new_content = read_blob(&root, "HEAD", "work.rs").unwrap();

        assert!(
            old_content.contains("fn original"),
            "old blob: {old_content:?}"
        );
        assert!(
            new_content.contains("fn revised"),
            "new blob: {new_content:?}"
        );
        assert!(
            !new_content.contains("fn dirty"),
            "new blob should not see working tree"
        );
    }

    // -----------------------------------------------------------------------
    // Step 2b tests: list_rs_files
    // -----------------------------------------------------------------------

    /// L1 — list_rs_files returns correctly filtered, sorted eligible paths.
    ///
    /// Tree layout:
    ///   src/lib.rs               → eligible
    ///   src/main.rs              → eligible
    ///   src/bin/worker.rs        → eligible
    ///   src/engine.rs            → eligible
    ///   src/engine/core.rs       → eligible
    ///   src/build.rs             → eligible (not repo-root build.rs)
    ///   src/tests/helper.rs      → excluded (component "tests")
    ///   tests/integration.rs     → excluded (component "tests")
    ///   examples/demo.rs         → excluded (component "examples")
    ///   benches/performance.rs   → excluded (component "benches")
    ///   build.rs                 → excluded (repo-root build.rs)
    #[test]
    fn list_rs_files_sorted_and_filtered() {
        let (repo, root) = make_repo();

        // Eligible files
        write_file(&repo, &root, "src/lib.rs", "fn lib() {}");
        write_file(&repo, &root, "src/main.rs", "fn main() {}");
        write_file(&repo, &root, "src/bin/worker.rs", "fn main() {}");
        write_file(&repo, &root, "src/engine.rs", "fn engine() {}");
        write_file(&repo, &root, "src/engine/core.rs", "fn core() {}");
        write_file(&repo, &root, "src/build.rs", "// not root build.rs");

        // Excluded files
        write_file(&repo, &root, "src/tests/helper.rs", "fn helper() {}");
        write_file(&repo, &root, "tests/integration.rs", "fn test() {}");
        write_file(&repo, &root, "examples/demo.rs", "fn demo() {}");
        write_file(&repo, &root, "benches/performance.rs", "fn bench() {}");
        write_file(&repo, &root, "build.rs", "fn main() {}"); // repo-root build.rs

        commit(&repo, "all files");

        let result = list_rs_files(&root, "HEAD").unwrap();

        let expected = vec![
            "src/bin/worker.rs",
            "src/build.rs",
            "src/engine.rs",
            "src/engine/core.rs",
            "src/lib.rs",
            "src/main.rs",
        ];

        assert_eq!(
            result, expected,
            "unexpected file list.\ngot:      {result:?}\nexpected: {expected:?}"
        );
    }

    /// L2 — list_rs_files reads only the committed tree; working-tree changes
    /// and uncommitted files are invisible.
    #[test]
    fn list_rs_files_ignores_working_tree() {
        let (repo, root) = make_repo();

        write_file(&repo, &root, "src/lib.rs", "fn lib() {}");
        write_file(&repo, &root, "src/main.rs", "fn main() {}");
        commit(&repo, "initial commit");

        // Add uncommitted files to the working tree.
        // These files exist on disk but are not in the committed tree.
        let uncommitted_rs = root.join("src/uncommitted.rs");
        std::fs::create_dir_all(root.join("src/new_module")).unwrap();
        std::fs::write(&uncommitted_rs, "fn uncommitted() {}").unwrap();
        std::fs::write(root.join("src/new_module/helper.rs"), "fn helper() {}").unwrap();

        // Also modify an existing committed file without staging/committing.
        std::fs::write(root.join("src/lib.rs"), "fn modified_on_disk() {}").unwrap();

        // list_rs_files must reflect only the committed state.
        let result = list_rs_files(&root, "HEAD").unwrap();

        let expected = vec!["src/lib.rs", "src/main.rs"];

        assert_eq!(
            result, expected,
            "uncommitted files must not appear.\ngot: {result:?}"
        );
    }

    /// L3 — Invalid repository path returns an error (not a panic or empty vec).
    #[test]
    fn list_rs_files_invalid_repo_returns_error() {
        let result = list_rs_files(Path::new("C:\\nonexistent\\path"), "HEAD");
        assert!(result.is_err(), "expected error for invalid repo path");
        let msg = format!("{:#}", result.unwrap_err());
        assert!(
            msg.contains("Git repository"),
            "error should mention repository: {msg}"
        );
    }

    /// L4 — Invalid ref returns an error.
    #[test]
    fn list_rs_files_invalid_ref_returns_error() {
        let (repo, root) = make_repo();
        write_file(&repo, &root, "src/lib.rs", "fn lib() {}");
        commit(&repo, "initial");

        let result = list_rs_files(&root, "refs/heads/nonexistent-branch-xyz");
        assert!(result.is_err(), "expected error for invalid ref");
    }

    /// L5 — Exclusion is by exact component, not substring.
    /// Paths like `src/testing/parser.rs` or `src/example_utils.rs` must NOT
    /// be excluded.
    #[test]
    fn list_rs_files_excludes_by_exact_component_not_substring() {
        let (repo, root) = make_repo();

        // These should be INCLUDED — component names merely contain the excluded words
        write_file(&repo, &root, "src/testing/parser.rs", "fn p() {}");
        write_file(&repo, &root, "src/example_utils.rs", "fn e() {}");
        write_file(&repo, &root, "src/benchmark.rs", "fn b() {}");

        // These should be EXCLUDED — exact component match
        write_file(&repo, &root, "tests/integration.rs", "fn t() {}");
        write_file(&repo, &root, "examples/demo.rs", "fn d() {}");
        write_file(&repo, &root, "benches/perf.rs", "fn p() {}");

        commit(&repo, "mixed paths");

        let result = list_rs_files(&root, "HEAD").unwrap();

        // Included
        assert!(
            result.contains(&"src/testing/parser.rs".to_string()),
            "src/testing/parser.rs must be included: {result:?}"
        );
        assert!(
            result.contains(&"src/example_utils.rs".to_string()),
            "src/example_utils.rs must be included: {result:?}"
        );
        assert!(
            result.contains(&"src/benchmark.rs".to_string()),
            "src/benchmark.rs must be included: {result:?}"
        );

        // Excluded
        assert!(
            !result.contains(&"tests/integration.rs".to_string()),
            "tests/integration.rs must be excluded: {result:?}"
        );
        assert!(
            !result.contains(&"examples/demo.rs".to_string()),
            "examples/demo.rs must be excluded: {result:?}"
        );
        assert!(
            !result.contains(&"benches/perf.rs".to_string()),
            "benches/perf.rs must be excluded: {result:?}"
        );
    }

    // -----------------------------------------------------------------------
    // Phase 3 Step 3a tests: list_test_rs_files & compute_file_churn
    // -----------------------------------------------------------------------

    fn commit_at(repo: &git2::Repository, message: &str, timestamp_secs: i64) -> git2::Oid {
        let sig =
            git2::Signature::new("Test", "test@test.com", &git2::Time::new(timestamp_secs, 0))
                .unwrap();
        let tree_oid = repo.index().unwrap().write_tree().unwrap();
        let tree = repo.find_tree(tree_oid).unwrap();
        let parent_commits: Vec<git2::Commit> = repo
            .head()
            .ok()
            .and_then(|h| h.peel_to_commit().ok())
            .map(|c| vec![c])
            .unwrap_or_default();
        let parent_refs: Vec<&git2::Commit> = parent_commits.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parent_refs)
            .unwrap()
    }

    #[test]
    fn list_test_rs_files_sorted_and_nested() {
        let (repo, root) = make_repo();

        write_file(&repo, &root, "src/lib.rs", "fn lib() {}");
        write_file(&repo, &root, "src/tests.rs", "// file named tests.rs");
        write_file(&repo, &root, "src/testing/mod.rs", "fn t() {}");
        write_file(&repo, &root, "tests/z_last.rs", "#[test] fn z() {}");
        write_file(&repo, &root, "tests/a_first.rs", "#[test] fn a() {}");
        write_file(&repo, &root, "tests/common/helpers.rs", "pub fn h() {}");
        write_file(&repo, &root, "tests/notes.txt", "not rust");
        write_file(
            &repo,
            &root,
            "crates/api/tests/http.rs",
            "#[test] fn h() {}",
        );
        write_file(&repo, &root, "src/tests/inline_helper.rs", "fn ih() {}");
        commit(&repo, "layout");

        let found = list_test_rs_files(&root, "HEAD").unwrap();
        assert_eq!(
            found,
            vec![
                "crates/api/tests/http.rs",
                "src/tests/inline_helper.rs",
                "tests/a_first.rs",
                "tests/common/helpers.rs",
                "tests/z_last.rs",
            ]
        );

        // Existing list_rs_files behavior remains completely unchanged.
        let non_tests = list_rs_files(&root, "HEAD").unwrap();
        assert!(non_tests.contains(&"src/lib.rs".to_string()));
        assert!(non_tests.contains(&"src/tests.rs".to_string()));
        assert!(non_tests.contains(&"src/testing/mod.rs".to_string()));
        assert!(
            !non_tests
                .iter()
                .any(|p| p.contains("/tests/") || p.starts_with("tests/"))
        );
    }

    #[test]
    fn list_test_rs_files_ignores_working_tree() {
        let (repo, root) = make_repo();
        write_file(&repo, &root, "tests/committed.rs", "#[test] fn c() {}");
        commit(&repo, "init");

        // Uncommitted test file on disk must not appear.
        std::fs::write(root.join("tests/uncommitted.rs"), "#[test] fn u() {}").unwrap();
        std::fs::remove_file(root.join("tests/committed.rs")).unwrap();

        let found = list_test_rs_files(&root, "HEAD").unwrap();
        assert_eq!(found, vec!["tests/committed.rs"]);
    }

    #[test]
    fn churn_counts_inside_and_outside_90_day_window() {
        let (repo, root) = make_repo();
        let day = 86_400_i64;
        let base_ts = 1_700_000_000_i64;

        // Outside 90-day window (120d and 95d ago).
        write_file(&repo, &root, "src/lib.rs", "fn v1() {}\n");
        write_file(&repo, &root, "src/quiet.rs", "fn q() {}\n");
        commit_at(&repo, "c1", base_ts - 120 * day);

        write_file(&repo, &root, "src/lib.rs", "fn v2() {}\n");
        commit_at(&repo, "c2", base_ts - 95 * day);

        // Inside 90-day window (90d exact boundary, 30d ago, target at 0d).
        write_file(&repo, &root, "src/lib.rs", "fn v3() {}\n");
        commit_at(&repo, "c3", base_ts - 90 * day);

        write_file(&repo, &root, "src/lib.rs", "fn v4() {}\n");
        commit_at(&repo, "c4", base_ts - 30 * day);

        write_file(&repo, &root, "src/other.rs", "fn o() {}\n");
        commit_at(&repo, "c5", base_ts);

        let targets = vec![
            "src/lib.rs".to_string(),
            "src/other.rs".to_string(),
            "src/quiet.rs".to_string(),
        ];
        let r1 = compute_file_churn(&root, "HEAD", &targets, 90, 500).unwrap();
        let r2 = compute_file_churn(&root, "HEAD", &targets, 90, 500).unwrap();

        assert_eq!(r1, r2, "churn report must be deterministic");
        assert_eq!(r1.target_timestamp, base_ts);
        assert_eq!(r1.window_days, 90);
        // All 5 first-parent commits are visited so non-monotonic ancestors cannot be missed.
        assert_eq!(r1.commits_inspected, 5);
        assert!(!r1.truncated_by_limit);
        assert_eq!(r1.status, ChurnStatus::Complete);

        let counts = r1.file_commit_counts.unwrap();
        assert_eq!(counts["src/lib.rs"], 2);
        assert_eq!(counts["src/other.rs"], 1);
        assert_eq!(counts["src/quiet.rs"], 0);
    }

    #[test]
    fn churn_initial_commit_is_complete_history() {
        let (repo, root) = make_repo();
        write_file(&repo, &root, "src/lib.rs", "fn only() {}\n");
        commit_at(&repo, "initial", 1_700_000_000);

        let report =
            compute_file_churn(&root, "HEAD", &["src/lib.rs".to_string()], 90, 500).unwrap();
        assert_eq!(report.commits_inspected, 1);
        assert!(!report.truncated_by_limit);
        assert_eq!(report.status, ChurnStatus::Complete);
        let counts = report.file_commit_counts.unwrap();
        assert_eq!(counts["src/lib.rs"], 1);
    }

    #[test]
    fn churn_non_monotonic_timestamps_do_not_drop_ancestor() {
        let (repo, root) = make_repo();
        let day = 86_400_i64;
        let base_ts = 1_700_000_000_i64;

        // C1 (root, T-10d) modifies src/lib.rs (inside window).
        write_file(&repo, &root, "src/lib.rs", "fn v1() {}\n");
        commit_at(&repo, "c1", base_ts - 10 * day);

        // C2 (child, T-100d) modifies another file (outside window, out-of-order timestamp).
        write_file(&repo, &root, "src/other.rs", "fn o() {}\n");
        commit_at(&repo, "c2", base_ts - 100 * day);

        // C3 (target, T) modifies src/lib.rs (inside window).
        write_file(&repo, &root, "src/lib.rs", "fn v2() {}\n");
        commit_at(&repo, "c3", base_ts);

        let report =
            compute_file_churn(&root, "HEAD", &["src/lib.rs".to_string()], 90, 500).unwrap();
        assert_eq!(report.commits_inspected, 3);
        assert!(!report.truncated_by_limit);
        assert_eq!(report.status, ChurnStatus::Complete);
        assert_eq!(report.file_commit_counts.unwrap()["src/lib.rs"], 2);
    }

    #[test]
    fn churn_future_dated_ancestor_consumes_budget_without_counting() {
        let (repo, root) = make_repo();
        let day = 86_400_i64;
        let base_ts = 1_700_000_000_i64;

        // C1 (root, T-10d) modifies src/lib.rs.
        write_file(&repo, &root, "src/lib.rs", "fn v1() {}\n");
        commit_at(&repo, "c1", base_ts - 10 * day);

        // C2 (future-dated T+5d) modifies src/lib.rs.
        write_file(&repo, &root, "src/lib.rs", "fn future() {}\n");
        commit_at(&repo, "c2", base_ts + 5 * day);

        // C3 (target, T) modifies src/other.rs.
        write_file(&repo, &root, "src/other.rs", "fn o() {}\n");
        commit_at(&repo, "c3", base_ts);

        // With max_commits = 2: C3 and C2 consume the budget, C1 remains -> Partial,
        // and future-dated C2 must NOT be counted in src/lib.rs churn.
        let capped = compute_file_churn(
            &root,
            "HEAD",
            &["src/lib.rs".to_string(), "src/other.rs".to_string()],
            90,
            2,
        )
        .unwrap();
        assert_eq!(capped.commits_inspected, 2);
        assert!(capped.truncated_by_limit);
        assert_eq!(capped.status, ChurnStatus::Partial);
        let counts = capped.file_commit_counts.unwrap();
        assert_eq!(counts["src/lib.rs"], 0);
        assert_eq!(counts["src/other.rs"], 1);
    }

    #[test]
    fn churn_exact_max_commits_boundary() {
        let (repo, root) = make_repo();
        let base_ts = 1_700_000_000_i64;

        for i in 0..5 {
            write_file(&repo, &root, "src/lib.rs", &format!("fn v{i}() {{}}\n"));
            commit_at(&repo, &format!("c{i}"), base_ts - (5 - i) * 60);
        }

        // Exactly 5 commits with no further parent -> Complete.
        let exact = compute_file_churn(&root, "HEAD", &["src/lib.rs".to_string()], 90, 5).unwrap();
        assert_eq!(exact.commits_inspected, 5);
        assert!(!exact.truncated_by_limit);
        assert_eq!(exact.status, ChurnStatus::Complete);
        assert_eq!(exact.file_commit_counts.unwrap()["src/lib.rs"], 5);

        // Add a 6th commit: max_commits = 5 now leaves a parent remaining -> Partial.
        write_file(&repo, &root, "src/lib.rs", "fn v5() {}\n");
        commit_at(&repo, "c5", base_ts);

        let over = compute_file_churn(&root, "HEAD", &["src/lib.rs".to_string()], 90, 5).unwrap();
        assert_eq!(over.commits_inspected, 5);
        assert!(over.truncated_by_limit);
        assert_eq!(over.status, ChurnStatus::Partial);
        assert_eq!(over.file_commit_counts.unwrap()["src/lib.rs"], 5);
    }

    #[test]
    fn churn_counts_root_commit_file_creation_in_two_commit_repo() {
        let (repo, root) = make_repo();
        let base_ts = 1_700_000_000_i64;

        write_file(&repo, &root, "src/a.rs", "fn a() {}\n");
        commit_at(&repo, "root", base_ts - 60);

        write_file(&repo, &root, "src/b.rs", "fn b() {}\n");
        commit_at(&repo, "second", base_ts);

        let report = compute_file_churn(
            &root,
            "HEAD",
            &["src/a.rs".to_string(), "src/b.rs".to_string()],
            90,
            500,
        )
        .unwrap();
        assert_eq!(report.commits_inspected, 2);
        assert_eq!(report.status, ChurnStatus::Complete);
        let counts = report.file_commit_counts.unwrap();
        assert_eq!(counts["src/a.rs"], 1);
        assert_eq!(counts["src/b.rs"], 1);
    }

    #[test]
    fn churn_zero_max_commits_returns_partial_without_counts() {
        let (repo, root) = make_repo();
        write_file(&repo, &root, "src/lib.rs", "fn a() {}\n");
        commit_at(&repo, "root", 1_700_000_000);

        let report = compute_file_churn(&root, "HEAD", &["src/lib.rs".to_string()], 90, 0).unwrap();
        assert_eq!(report.commits_inspected, 0);
        assert!(report.truncated_by_limit);
        assert_eq!(report.status, ChurnStatus::Partial);
        assert!(report.file_commit_counts.is_none());
    }

    #[test]
    fn churn_truncates_at_500_commit_limit() {
        let (repo, root) = make_repo();
        let base_ts = 1_700_000_000_i64;
        // 505 commits all within the last 90 days (10s apart).
        for i in 0..505 {
            write_file(&repo, &root, "src/hot.rs", &format!("fn v{i}() {{}}\n"));
            commit_at(&repo, &format!("c{i}"), base_ts - (505 - i) * 10);
        }

        let report = compute_file_churn(
            &root,
            "HEAD",
            &["src/hot.rs".to_string()],
            DEFAULT_CHURN_WINDOW_DAYS,
            DEFAULT_CHURN_MAX_COMMITS,
        )
        .unwrap();

        assert_eq!(report.commits_inspected, 500);
        assert!(report.truncated_by_limit);
        assert_eq!(report.status, ChurnStatus::Partial);
        let counts = report.file_commit_counts.unwrap();
        assert_eq!(counts["src/hot.rs"], 500);
    }

    #[test]
    fn churn_rename_resets_history_documented_limitation() {
        let (repo, root) = make_repo();
        let day = 86_400_i64;
        let base_ts = 1_700_000_000_i64;

        write_file(&repo, &root, "src/old.rs", "fn a() {}\n");
        commit_at(&repo, "add old", base_ts - 20 * day);

        write_file(&repo, &root, "src/old.rs", "fn a() { let _x = 1; }\n");
        commit_at(&repo, "edit old", base_ts - 10 * day);

        std::fs::rename(root.join("src/old.rs"), root.join("src/new.rs")).unwrap();
        let mut idx = repo.index().unwrap();
        idx.remove_path(Path::new("src/old.rs")).unwrap();
        idx.add_path(Path::new("src/new.rs")).unwrap();
        idx.write().unwrap();
        commit_at(&repo, "rename", base_ts);

        let report = compute_file_churn(
            &root,
            "HEAD",
            &["src/new.rs".to_string(), "src/old.rs".to_string()],
            90,
            500,
        )
        .unwrap();
        assert_eq!(report.status, ChurnStatus::Complete);
        let counts = report.file_commit_counts.unwrap();
        // Rename is not followed: new.rs sees only the rename commit (1),
        // old.rs sees add + edit + removal (3).
        assert_eq!(counts["src/new.rs"], 1);
        assert_eq!(counts["src/old.rs"], 3);
    }

    #[test]
    fn churn_invalid_ref_returns_error() {
        let (repo, root) = make_repo();
        write_file(&repo, &root, "src/lib.rs", "fn a() {}\n");
        commit_at(&repo, "init", 1_700_000_000);

        let err = compute_file_churn(&root, "no-such-ref", &["src/lib.rs".to_string()], 90, 500);
        assert!(err.is_err());
    }
}
