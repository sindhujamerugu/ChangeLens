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
}
