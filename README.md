# ChangeLens — Explainable AI Change-Impact Analyzer

ChangeLens analyses a Git diff and reports which Rust functions were modified
between two commits.  It reads file content directly from Git commit objects,
so results are independent of the current state of the working tree.

---

## Phase 1 — What is supported

| Feature | Status |
|---|---|
| Rust (`.rs`) source files | ✅ Supported |
| Added, modified, deleted functions | ✅ Supported |
| Deletion-only commits | ✅ Supported (old-side analysis) |
| Renamed files | ✅ Supported |
| Reading from Git commit blobs | ✅ Supported |
| Deterministic output ordering | ✅ Supported |
| Closures (`\|x\| { … }`) | ⚠ Not counted — see limitations |
| Proc-macro generated functions | ⚠ Not counted — see limitations |
| Dependency graph | 🔜 Phase 2 |
| Risk scoring | 🔜 Phase 3 |
| LLM explanations | 🔜 Phase 5 |

---

## Installation

Prerequisites: Rust stable (≥ 1.70), and on Windows the MSVC C++ build tools
(for compiling the bundled libgit2 and tree-sitter grammars).

```
git clone <repo>
cd ChangeLens
cargo build --release
```

The compiled binary is at `target/release/changelens.exe` (Windows) or
`target/release/changelens` (Linux/macOS).

---

## Usage

```
changelens --repo <path> --from <base-ref> --to <target-ref>
```

| Flag | Default | Description |
|---|---|---|
| `--repo` / `-r` | `.` | Path to the Git repository root |
| `--from` / `-f` | `HEAD~1` | Base (older) Git reference |
| `--to` / `-t` | `HEAD` | Target (newer) Git reference |

**Examples:**

```bash
# Compare the last two commits in the current repo
changelens

# Compare two specific branches
changelens --repo /path/to/repo --from main --to feature/my-branch

# Compare two commit SHAs
changelens --repo . --from abc1234 --to def5678

# Compare a release tag with HEAD
changelens --repo . --from v1.0.0 --to HEAD
```

---

## How it works

### Old-side and new-side analysis

A Git diff contains two sides:

- **Old side** (`--from` ref): lines that existed before the change.
  Used to identify functions that had lines **deleted**.
- **New side** (`--to` ref): lines as they exist after the change.
  Used to identify functions that received **added or modified** lines.

ChangeLens runs the analysis twice per file:

1. It reads the file content from the **base commit blob** and matches
   old-side changed line ranges against function spans to find functions
   that had lines removed.
2. It reads the file content from the **target commit blob** and matches
   new-side changed line ranges against function spans to find functions
   that received new or modified lines.

Both results are merged.  A function that had lines both removed and added
(a typical modification) is reported once, labelled `[modified]`.

### Why Git blobs, not the filesystem?

If ChangeLens read source files from the working tree, the analysis would be
wrong whenever:
- The working tree has uncommitted changes.
- `--to` points to an older commit than `HEAD`.
- The repo is in a detached HEAD state.

Reading from Git objects ensures the analysis always matches the specified
commits exactly.

### Rename detection

libgit2's rename detection is enabled with a similarity threshold.  When a
file is renamed between commits, ChangeLens reports both the old and new paths
and analyses functions using the appropriate blob for each side.

---

## Known limitations

### Closures are not detected

Closures like `let handler = |req| { process(req) };` are `closure_expression`
nodes in tree-sitter's Rust grammar, not `function_item` nodes.  They are not
counted as functions in Phase 1.

### Proc-macro generated functions are invisible

Functions emitted by proc-macros (e.g. `#[async_trait]`, `#[derive(Debug)]`,
custom attribute macros) are expanded by the Rust compiler *after* parsing.
tree-sitter operates on the original source text, so these generated functions
are not visible to ChangeLens.

### Only Rust is supported

Phase 1 supports `.rs` files only.  TypeScript, Python, and other languages
are planned for a later phase.

---

## Running tests

```bash
cargo test
```

The test suite includes:
- Unit tests for the interval-overlap logic in `diff.rs`
- Unit tests for function extraction in `parser.rs` (including async functions)
- Integration tests in `git.rs` that create real temporary Git repositories
  and exercise added, modified, deleted, deletion-only, and renamed file
  scenarios.

---

## Project structure

```
src/
  main.rs     CLI entry point; wires git → parser → diff → stdout
  git.rs      Git repo access, diff extraction, blob reads
  parser.rs   tree-sitter Rust parser; extracts function spans
  diff.rs     Interval-overlap matcher; maps line ranges to functions
build.rs      Windows MSVC linker fix for libgit2 (advapi32)
```
