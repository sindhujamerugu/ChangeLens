# ChangeLens Phase 2 — Complete Architecture Proposal (R14)

Document location: `D:\Rust\Projects\ChangeLens\docs\phase2-architecture-r14.md`

This document is the authoritative Phase 2 architecture specification.
It supersedes all earlier revision proposals (R1–R13).
No implementation has started. No Phase 1 source files have been modified.

---

## A. R13 → R14 Change Summary

| # | Area | R13 | R14 |
|---|---|---|---|
| 1 | F6–F9 and Mod6–Mod9 fixtures | Paths stated correctly in prose but derivation steps were implicit | Every row now shows the complete step-by-step derivation: `root_dir` + each `M` segment as a directory + `name` as file stem; no implicit components |
| 2 | `src/bin/<name>.rs` crate roots | `root_dir` for binary targets mentioned but not fully specified for sibling module resolution | `root_dir = src/` explicitly for all targets in a standard package; added Mod-Bin1–Mod-Bin2 fixtures showing module paths from a binary crate root |
| 3 | Nested local functions | `fn_def_index` assigned to all `function_item` nodes; no special treatment for nested functions | Nested local `fn` items (functions defined inside another function's body) receive `fn_def_index` values and an `is_local_fn: bool` flag; they are excluded from cross-call candidate collection (§5.6); within-function calls to them are `NotFound` unless same-file same-fn-body matching is added in a later phase |
| 4 | BFS predecessor comparator and path reconstruction | `better_of` had four levels but was underspecified; stale-entry handling described vaguely | Stale-entry check explicitly stated as `dist[node] < queued_distance` on dequeue; `better_of` comparator precisely defined with all four levels; `path_dest` consistency invariant added to reconstruction |
| 5 | Test counts | P counted as 16; total new = 142; grand total = 170; Step 2a said 70 | P re-counted as 18 (P1–P16 plus P4b and P11b); total new = 150; grand total = 178; all step totals corrected |

---

## B. What remains unsupported

Trait-object dispatch, function pointers, proc-macro expansion, `Cargo.toml` parsing,
cross-crate resolution, integration/example/bench/build crates, deleted function caller
impact (requires base-commit graph), `for`/`if let`/`while let`/`match` bindings (safe
fallback defined), re-export chains, `#[path]` attributes, full Cargo workspace analysis,
type checking, closure call resolution, nested local function resolution.

---

## C. Remaining trade-offs

1. **`fn_def_index` is per-file.** Two `fn process()` in the same file at the same module
   level receive different indices and are distinct nodes. Resolution finds both →
   `Ambiguous`. Correct.
2. **Closure calls all unresolved.** High false-negative rate in async/closure-heavy code.
   Preferred over incorrect edges.
3. **Nested local functions excluded.** A `fn` defined inside another `fn`'s body is parsed
   and given a `SymbolId`, but it cannot be a resolution target from outside the enclosing
   function.
4. **Unsupported-binding and unsupported-param whole-function fallback.** Conservative.
5. **Function-body `use` whole-function fallback.** Conservative.
6. **BFS two-pass approach adds one full graph traversal.** Negligible for single-repository
   projects.

---

## 1. Phase 1 interface (confirmed unchanged)

```rust
// git.rs — unchanged
pub struct LineRange   { pub start: u32, pub end: u32 }
pub enum  DiffStatus   { Added, Modified, Deleted, Renamed }
pub struct FileDiff    {
    pub old_path: String, pub new_path: String,
    pub status: DiffStatus,
    pub old_ranges: Vec<LineRange>, pub new_ranges: Vec<LineRange>,
}
pub fn get_changed_files(repo_path: &Path, base_ref: &str, target_ref: &str)
    -> Result<Vec<FileDiff>>
pub fn read_blob(repo_path: &Path, ref_name: &str, file_path: &str) -> Result<String>

// parser.rs — unchanged
pub struct FunctionSpan { pub name: String, pub start_line: u32, pub end_line: u32 }
pub fn extract_functions(source: &str) -> Result<Vec<FunctionSpan>>
pub fn parse_file(path: &Path)         -> Result<Vec<FunctionSpan>>

// diff.rs — unchanged
pub struct ChangedFunction { pub name: String, pub start_line: u32, pub end_line: u32 }
pub fn find_changed_functions(functions: &[FunctionSpan], changed_ranges: &[LineRange])
    -> Vec<ChangedFunction>
```

No Phase 1 signatures change. Phase 2 adds new types and functions to `parser.rs` and
`git.rs` without altering the existing public surface.

---

## 2. Rust module-file resolution

### 2.1 Authoritative rule (Rust Reference)

> "When the module does not have a path attribute, the path to the file mirrors the
> logical module path. Ancestor module path components are directories."

**Single formula.** For a crate rooted at `<root_dir>`, a `mod name;` declaration at
logical module path `M = [m1, …, mK]` (not including `name`) produces:

```
Candidate 1:  <root_dir>/<m1>/…/<mK>/<name>.rs
Candidate 2:  <root_dir>/<m1>/…/<mK>/<name>/mod.rs
```

`M` is the full logical module path at the declaration site, including every inline `mod`
ancestor segment. The formula is uniform regardless of whether the declaring file is a
mod-rs or non-mod-rs file.

### 2.2 `root_dir` per crate root type

| Crate root file | `root_dir` |
|---|---|
| `src/lib.rs` | `src/` |
| `src/main.rs` | `src/` |
| `src/bin/worker.rs` | `src/bin/` |
| `crates/api/src/lib.rs` | `crates/api/src/` |
| `crates/api/src/main.rs` | `crates/api/src/` |
| `crates/api/src/bin/server.rs` | `crates/api/src/bin/` |

**Compiler-verified:** A `mod utils;` declaration in `src/bin/worker.rs` resolves to
`src/bin/utils.rs` or `src/bin/utils/mod.rs` — **not** `src/utils.rs`. The `root_dir`
for a binary under `src/bin/` is `src/bin/`, not `src/`.

Binary crate roots under `src/bin/` have their own `root_dir` equal to the directory
containing the binary file. They do **not** share `src/` with the library or main binary.

**Cargo configuration note — important distinction:**

Three separate concerns apply to files under `src/bin/`:

1. **Rust module resolution** (`mod name;` declarations):
   This follows the standard Rust Reference rule. `mod utils;` in `src/bin/worker.rs`
   resolves to `src/bin/utils.rs` or `src/bin/utils/mod.rs` because the module directory
   of `src/bin/worker.rs` is `src/bin/`. This is what ChangeLens analyses.

2. **Cargo binary target discovery** (separate from module resolution):
   By default, Cargo treats every `.rs` file directly under `src/bin/` as an independent
   binary target. If `src/bin/utils.rs` exists alongside `src/bin/worker.rs`, Cargo will
   attempt to compile `utils.rs` as a binary named `utils` and demand a `main` function
   in it — regardless of whether `worker.rs` declares `mod utils;`.

3. **Fixture isolation:**
   The compiler fixture used to verify this behaviour required `autobins = false` and an
   explicit `[[bin]]` entry in `Cargo.toml` to prevent Cargo from treating `utils.rs` as
   a second binary target. This isolated pure Rust module resolution from Cargo
   target-discovery. With that configuration, `cargo build` succeeded cleanly with no
   errors, confirming that `src/bin/utils.rs` is the correct module file location.

   This is a **Cargo configuration consideration**, not a Rust module-resolution failure.
   In a real project, sibling module files under `src/bin/` must be excluded from
   auto-discovery (via `autobins = false` or `#[path]`-based conventions) if they are
   intended as module files rather than binary entry points.

### 2.3 Explicit derivation of every fixture (F1–F11)

Each row shows the complete step-by-step derivation.

| # | Declaring file | `root_dir` | `M` at decl site | `name` | Step-by-step derivation | Candidate `.rs` | Candidate `mod.rs` | Status |
|---|---|---|---|---|---|---|---|---|
| F1 | `src/lib.rs` | `src/` | `[]` | `engine` | `src/` + `engine` | `src/engine.rs` | `src/engine/mod.rs` | Resolved (one exists) |
| F2 | `src/main.rs` | `src/` | `[]` | `engine` | `src/` + `engine` | `src/engine.rs` | `src/engine/mod.rs` | Resolved (one exists) |
| F3 | `src/engine.rs` (owned `crate::engine`) | `src/` | `["engine"]` | `core` | `src/` + `engine/` + `core` | `src/engine/core.rs` | `src/engine/core/mod.rs` | Resolved |
| F4 | `src/engine/mod.rs` (owned `crate::engine`) | `src/` | `["engine"]` | `core` | `src/` + `engine/` + `core` | `src/engine/core.rs` | `src/engine/core/mod.rs` | Same candidates as F3 |
| F5 | `src/engine/core.rs` (owned `crate::engine::core`) | `src/` | `["engine","core"]` | `utils` | `src/` + `engine/` + `core/` + `utils` | `src/engine/core/utils.rs` | `src/engine/core/utils/mod.rs` | Resolved |
| F6 | `src/lib.rs` | `src/` | `["outer"]` (inline `mod outer {}`) | `inner` | `src/` + `outer/` + `inner` | `src/outer/inner.rs` | `src/outer/inner/mod.rs` | Resolved |
| F7 | `src/lib.rs` | `src/` | `["a","b"]` (inline `mod a { mod b {} }`) | `c` | `src/` + `a/` + `b/` + `c` | `src/a/b/c.rs` | `src/a/b/c/mod.rs` | Resolved |
| F8 | `src/engine.rs` (owned `["engine"]`) | `src/` | `["engine","utils"]` (inline `mod utils {}`) | `helpers` | `src/` + `engine/` + `utils/` + `helpers` | `src/engine/utils/helpers.rs` | `src/engine/utils/helpers/mod.rs` | Resolved |
| F9 | `src/engine/mod.rs` (owned `["engine"]`) | `src/` | `["engine","utils"]` (inline `mod utils {}`) | `helpers` | `src/` + `engine/` + `utils/` + `helpers` | `src/engine/utils/helpers.rs` | `src/engine/utils/helpers/mod.rs` | Same as F8 |
| F10 | `src/lib.rs` | `src/` | `[]` | `engine` | both present | — | — | `AmbiguousModuleFile` |
| F11 | `src/lib.rs` | `src/` | `[]` | `missing` | neither present | — | — | `FileNotFound` |

**Verification of F6:** `root_dir=src/`, `M=["outer"]`, `name="inner"`.
Derivation: `src/` + `outer/` + `inner` = `src/outer/inner.rs`. ✓

**Verification of F7:** `root_dir=src/`, `M=["a","b"]`, `name="c"`.
Derivation: `src/` + `a/` + `b/` + `c` = `src/a/b/c.rs`. ✓

**Verification of F8:** `root_dir=src/`, `M=["engine","utils"]`, `name="helpers"`.
Derivation: `src/` + `engine/` + `utils/` + `helpers` = `src/engine/utils/helpers.rs`. ✓

### 2.4 `ModDeclaration`

```rust
pub struct ModDeclaration {
    pub declaring_file: String,
    pub declared_name: String,
    /// candidate_paths[0] = complete <root_dir>/<M segments>/<name>.rs
    /// candidate_paths[1] = complete <root_dir>/<M segments>/<name>/mod.rs
    /// Both paths are complete, repo-relative, forward-slash separated.
    pub candidate_paths: [String; 2],
    /// Full logical module path: M + [declared_name]
    pub declared_mod_path: Vec<String>,
    pub has_path_attribute: bool,
}
```

### 2.5 `ModuleResolutionStatus`

```rust
pub enum ModuleResolutionStatus {
    /// Exactly one candidate found in the snapshot.
    Resolved(String),
    /// Neither candidate found.
    FileNotFound,
    /// Both name.rs AND name/mod.rs found — never pick one.
    AmbiguousModuleFile,
    /// #[path = "…"] present — never resolve.
    UnsupportedPathAttribute,
}
```

---

## 3. `CrateId` and crate-root discovery

### 3.1 `CrateId`

```rust
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CrateId {
    pub root_file: String,
    pub confidence: CrateConfidence,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CrateConfidence {
    /// Matches a supported conventional pattern at expected depth.
    /// May participate in cross-file resolution after ownership validation.
    Conventional,
    /// Matches a pattern at greater depth or unusual layout.
    /// Never used for cross-file resolved edges.
    Heuristic,
}

impl CrateId {
    /// Sentinel used for Unowned files.
    /// root_file is empty; confidence is Heuristic.
    /// Never used for cross-file resolution.
    pub fn unowned() -> Self {
        CrateId { root_file: String::new(), confidence: CrateConfidence::Heuristic }
    }

    pub fn is_unowned_sentinel(&self) -> bool {
        self.root_file.is_empty()
    }
}
```

### 3.2 Discovery patterns

Depth = number of non-empty segments before the final `src/` component.

| Pattern | Depth | Confidence | `root_dir` |
|---|---|---|---|
| `src/lib.rs` | 0 | Conventional | `src/` |
| `src/main.rs` | 0 | Conventional | `src/` |
| `src/bin/<name>.rs` | 0 | Conventional | `src/bin/` |
| `<p1>/src/lib.rs` | 1 | Conventional | `<p1>/src/` |
| `<p1>/src/main.rs` | 1 | Conventional | `<p1>/src/` |
| `<p1>/src/bin/<name>.rs` | 1 | Conventional | `<p1>/src/bin/` |
| `<p1>/<p2>/src/lib.rs` | 2 | Conventional | `<p1>/<p2>/src/` |
| `<p1>/<p2>/src/main.rs` | 2 | Conventional | `<p1>/<p2>/src/` |
| Any `lib.rs` or `main.rs` at depth > 2 | >2 | Heuristic | — |

`src/lib.rs`, `src/main.rs`, and `src/bin/worker.rs` produce **three separate `CrateId`s**
with fully independent namespaces, all with `root_dir = src/`.

**Heuristic roots:** Discovered and listed in diagnostics. Never used for cross-file
`ResolvedEdge`s. Explicitly excluded from Rule 3 candidate collection.

**Excluded entirely from analysis:** `tests/`, `examples/`, `benches/`, `build.rs`.
Reported in CLI diagnostics.

---

## 4. File-ownership model

### 4.1 `CrateOwnership` and `FileOwnership`

```rust
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CrateOwnership {
    pub crate_id: CrateId,
    pub logical_mod_path: Vec<String>,
}

pub enum FileOwnership {
    /// Owned by exactly one crate. Cross-file resolution allowed.
    OwnedBy(CrateOwnership),
    /// Reachable from multiple crates. Each crate has its own logical path.
    /// Cross-file calls involving this file → UnresolvedCall { SharedFileOwnership }.
    /// Within-file calls resolved separately per crate context.
    SharedBy(Vec<CrateOwnership>),
    /// Not reachable from any discovered crate root.
    Unowned,
}
```

### 4.2 Cross-file resolution policy

| `FileOwnership` | Cross-file calls |
|---|---|
| `OwnedBy(co)`, `co.crate_id == caller_crate`, `Conventional` | Allowed |
| `OwnedBy(co)`, `co.crate_id != caller_crate` | `CrossCrateCallNotSupported` |
| `OwnedBy(co)`, `Heuristic` | `HeuristicCrateRoot` |
| `SharedBy(…)` | `SharedFileOwnership` |
| `Unowned` | `UnverifiedModuleOwnership` |

For `SharedBy` and `Unowned` files: same-module candidates restricted to
`SymbolId.file == calling_file`. Method calls → `SharedFileOwnership`.

### 4.3 Declaration-graph traversal (per crate root)

For each `CrateId` in sorted order:
1. Queue starts with the crate root file.
2. For each file in queue (processed in sorted path order):
   - Parse `ModDeclaration`s.
   - For each declaration: compute `ModuleResolutionStatus` (§2.5).
   - `Resolved(path)` and not yet seen by any crate → `OwnedBy`. Enqueue.
   - `Resolved(path)` already owned by a different crate → upgrade to `SharedBy`.
     Continue traversal for both crates independently.
   - `Resolved(path)` already owned by this same crate → `DuplicateClaim`. Do not re-enqueue.
   - `FileNotFound`, `AmbiguousModuleFile`, `UnsupportedPathAttribute` → record diagnostic.

Result: `BTreeMap<String, FileOwnership>`.

---

## 5. `SymbolId`, `ImplContext`, and `fn_def_index`

### 5.1 `ImplContext`

```rust
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImplContext {
    /// A free function — not inside any impl block.
    Free,
    /// impl Foo { fn m }  or  impl Container<u32> { fn m }
    /// Stores the normalized Self type repr.
    Inherent(String),
    /// impl Display for Foo { fn m }
    TraitImpl { trait_repr: String, type_repr: String },
}
```

No `impl_block_index`. `fn_def_index` on `SymbolId` provides complete disambiguation.

**Normalization rules (textual, no semantic analysis):**
- Collapse all internal whitespace.
- Remove spaces adjacent to `<`, `>`, `,`.
- Strip lifetime parameters and their delimiters.
- Strip `impl<T>` generic parameter list.
- Preserve all other generic arguments.

```
impl Foo                     → Inherent("Foo")
impl Container<u32>          → Inherent("Container<u32>")
impl<T> Container<T>         → Inherent("Container<T>")
impl<'a> Wrapper<'a, T>      → Inherent("Wrapper<T>")
impl Display for Foo         → TraitImpl { "Display", "Foo" }
impl Into<u32> for Foo       → TraitImpl { "Into<u32>", "Foo" }
```

### 5.2 `fn_def_index` — exact assignment rule

`fn_def_index` is a **per-file, 0-based, source-order counter** assigned to every
`function_item` node encountered during **pre-order traversal** of the entire file's
syntax tree.

**Procedure:**
Starting from the root node of the parsed file, walk every node in pre-order. Each time
a `function_item` node is encountered, assign it the current counter value and increment
the counter. The counter starts at 0 for the entire file and is never reset between
modules, impl blocks, or any other constructs.

**Properties:**
- Every `function_item` in the file — top-level, inside impl blocks, inside inline mod
  blocks, and **nested local functions** (functions defined inside another function's
  body) — receives a unique `fn_def_index`.
- `fn_def_index` is **not** always 0. It is 0 only for the first function in source order.
- For the same committed blob, the assignment is deterministic and stable.
- Duplicate function names in the same scope receive different indices → different
  `SymbolId`s → candidate collection returns both → `Ambiguous`.

**Example:**
```rust
fn first() {}           // fn_def_index = 0
impl Foo {
    fn second() {}      // fn_def_index = 1
    fn third() {}       // fn_def_index = 2
}
fn fourth() {
    fn nested_local() {}  // fn_def_index = 3  (nested local function)
}
fn fifth() {}           // fn_def_index = 4
```

### 5.3 Nested local functions

A `function_item` whose closest ancestor in the syntax tree that is also a `function_item`
is called a **nested local function**. The parser records `is_local_fn: bool` on each
`FunctionDef`.

**Nested local functions receive `SymbolId`s** (with `fn_def_index` assigned as above)
and are added as graph nodes. This preserves completeness of the node set.

**However, they are excluded from cross-call candidate collection** (§9.3 Rules 1–3).
When resolving a bare call `foo()` from any function (whether top-level or local), if the
only matching `SymbolId` is a nested local function in a different enclosing function, it
is treated as `NotFound`. This prevents creating false module-level dependency edges from
calls that could only resolve through non-module-level scoping.

**Within the same enclosing function:** calls to a local `fn` defined in the same function
body are currently also `NotFound` because we do not perform intra-function scope analysis
in Phase 2. This is a documented conservative false negative.

### 5.4 `SymbolId`

```rust
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymbolId {
    /// Identity of the crate this function belongs to.
    /// CrateId::unowned() for Unowned files.
    pub crate_id:     CrateId,
    /// Repo-relative forward-slash path.
    pub file:         String,
    /// Validated and final before graph node insertion.
    pub mod_path:     Vec<String>,
    /// Impl context. Distinct for inherent vs trait impls.
    pub impl_context: ImplContext,
    /// Function name as written in source.
    pub fn_name:      String,
    /// Per-file source-order index; unique within a file.
    /// 0 for the first function in the file, not for all functions.
    pub fn_def_index: u32,
}
```

**Ordering:** `crate_id.root_file` → `crate_id.confidence` → `file` → `mod_path` →
`impl_context` → `fn_name` → `fn_def_index`.

**`mod_path` is never provisional.** Set only after `FileOwnership` is fully resolved
(construction Step 6).

### 5.5 Unowned file `SymbolId`

Functions in `Unowned` files receive:
- `crate_id = CrateId::unowned()` (empty `root_file`, `Heuristic` confidence).
- `mod_path = []` (no ownership path is known).
- `fn_def_index` assigned from pre-order traversal of the file.

The `file` field still uniquely identifies which unowned file the function came from.
The within-file `file == calling_file` guard in Rule 3 prevents any cross-unowned-file
resolution even though all unowned files share the same sentinel `CrateId`.

### 5.6 Candidate collection

Candidate collection searches by
`(crate_id, context-dependent file filter, mod_path, impl_context, fn_name)`
**without filtering on `fn_def_index`**, and **excluding `is_local_fn = true` functions**.

If multiple `fn_def_index` values match all other fields, all are returned → `Ambiguous`.

### 5.7 `FunctionDef`

```rust
pub struct FunctionDef {
    pub id:          SymbolId,
    pub start_line:  u32,
    pub end_line:    u32,
    /// True if this function is defined inside another function's body.
    /// Excluded from cross-call candidate collection.
    pub is_local_fn: bool,
}
```

---

## 6. Import scopes

### 6.1 `ImportEntry`

```rust
pub struct ImportEntry {
    /// Name used at call sites in this scope (after alias if any).
    pub local_name: String,
    /// Crate-relative path of the MODULE containing the imported item.
    pub module_path: Vec<String>,
    /// Original item name in its defining module.
    pub item_name: String,
    pub unresolvable_reason: Option<ImportUnresolvableReason>,
}
```

**Examples:**

| `use` statement | `local_name` | `module_path` | `item_name` |
|---|---|---|---|
| `use crate::a::b::foo` | `"foo"` | `["a","b"]` | `"foo"` |
| `use crate::a::b::foo as run` | `"run"` | `["a","b"]` | `"foo"` |
| `use crate::a::foo as run` | `"run"` | `["a"]` | `"foo"` |
| `use self::foo` in mod `["x"]` | `"foo"` | `["x"]` | `"foo"` |
| `use super::foo` in mod `["a","b"]` | `"foo"` | `["a"]` | `"foo"` |

**How `use crate::a::foo as run; run()` resolves to `crate::a::foo`:**
1. Call site: `run()` bare call. No shadow. Look up `"run"` in module scope.
2. Found: `ImportEntry { local_name: "run", module_path: ["a"], item_name: "foo" }`.
3. Apply Rule 1 with `M = ["a"]` and `fn_name = "foo"` (using `item_name`).
4. Collect `SymbolId`s: same crate, `fn_name == "foo"`, `impl_context == Free`,
   `mod_path == ["a"]` exactly.
5. One match → `ResolvedEdge`.

### 6.2 `ModuleAliasEntry`

```rust
pub struct ModuleAliasEntry {
    pub local_alias: String,
    pub canonical_mod_path: Vec<String>,
    pub scope_id: ScopeId,
}
```

**Single-level module alias only.** `use crate::services as svc` →
`ModuleAliasEntry { alias: "svc", canonical: ["services"] }`. Call `svc::save()` resolves
using `M = ["services"]` and `fn_name = "save"`. Multi-segment path through alias
(`svc::sub::save()`) → `UnresolvedCall { AliasPathTooComplex }` immediately.

**Duplicate local names** in the same scope → `UnresolvedCall { DuplicateAlias }`.

### 6.3 Import classification — explicit two-way rule (Step 5b)

Runs after the full symbol table and ownership map are finalized.

**Form A — Explicit function alias: `use crate::a::foo as run`**
- `foo` validated as a free function in module `["a"]` → `ImportEntry { "run", ["a"], "foo" }`.
- `foo` not found as function but `["a","foo"]` is a known owned module →
  `ModuleAliasEntry { alias: "run", canonical: ["a","foo"] }`.
- Both or neither → `AmbiguousImportClassification`.

**Form B — Explicit module alias: `use crate::a::b as x`**
- `["a","b"]` is a known owned module AND `b` is not a function in `["a"]` →
  `ModuleAliasEntry { alias: "x", canonical: ["a","b"] }`.
- `b` is a known function in `["a"]` AND `["a","b"]` is not a known owned module →
  `ImportEntry { local_name: "x", module_path: ["a"], item_name: "b" }`.
- Both or neither → `AmbiguousImportClassification`.

**Form C — Unaliased import: `use crate::a::b`**
- `b` is a known function in `["a"]` AND `["a","b"]` is NOT a known owned module →
  `ImportEntry { "b", ["a"], "b" }`.
- `["a","b"]` is a known owned module AND `b` is NOT a function in `["a"]` →
  `ModuleAliasEntry { "b", ["a","b"] }`.
- Both → `ModuleAliasEntry` (conservative). Bare `b()` → `AmbiguousImportClassification`.
- Neither → `ImportEntry` with `UnknownPathAnchor`.

**Key principle:** `use crate::a::foo as run` where `foo` is validated as a function
**always** produces `ImportEntry`, never `ModuleAliasEntry`.

### 6.4 Import construction summary

| `use` form | Outcome |
|---|---|
| `use crate::a::b::foo` (foo is fn) | `ImportEntry { "foo", ["a","b"], "foo" }` |
| `use crate::a::b::foo as run` (foo is fn) | `ImportEntry { "run", ["a","b"], "foo" }` |
| `use crate::a::b as x` (b is module) | `ModuleAliasEntry { "x", ["a","b"] }` |
| `use crate::a::b as x` (b is fn) | `ImportEntry { "x", ["a"], "b" }` |
| `use crate::a::b as x` (ambiguous/unknown) | `AmbiguousImportClassification` |
| `use crate::a::b` (b is fn, not module) | `ImportEntry { "b", ["a"], "b" }` |
| `use crate::a::b` (b is module, not fn) | `ModuleAliasEntry { "b", ["a","b"] }` |
| `use crate::a::b` (both or neither) | `ModuleAliasEntry` (conservative) |
| `use self::foo` in mod `["x"]` | `ImportEntry { "foo", ["x"], "foo" }` |
| `use super::foo` in mod `["a","b"]` | `ImportEntry { "foo", ["a"], "foo" }` |
| `use a::*` | `GlobImport` |
| `use {a::foo, b::bar}` | Two entries each |
| `pub use …` | Same as `use` from declaring scope |
| `use unknown::foo` | `ImportEntry` with `UnknownPathAnchor` |

### 6.5 `ImportUnresolvableReason`

```rust
pub enum ImportUnresolvableReason {
    GlobImport,
    SuperBeyondCrateRoot,
    UnknownPathAnchor,
    AmbiguousImportClassification,
}
```

### 6.6 `ScopeId` and `Scope`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopeId(u32);

pub struct Scope {
    pub module_mod_path: Vec<String>,
    pub imports: Vec<ImportEntry>,
    pub module_aliases: Vec<ModuleAliasEntry>,
}
```

Each inline `mod` block gets a fresh `ScopeId`. File top-level gets a `ScopeId`.
**No parent-scope inheritance.** Module scopes are independent.

---

## 7. Shadowing detection — unified policy

### 7.1 Function body analysis

For each function `F`, before resolving any of its calls, produce four values:

```
shadow_names:              BTreeSet<String>
has_unsupported_bindings:  bool
has_unsupported_params:    bool
has_function_body_use:     bool
```

Scan `F`'s body tree **excluding bodies of `closure_expression` nodes**.

### 7.2 Calls inside closures → `InsideClosure`

Calls inside a `closure_expression` body → `UnresolvedCall { InsideClosure }`.
No enclosing-function analysis is applied.

### 7.3 Recognised and unrecognised binding forms

**Parameters (from `parameters` node of `function_item`):**

| Form | Action |
|---|---|
| Simple identifier `name: T`, `mut name: T`, `ref name: T` | Add `name` to `shadow_names` |
| Wildcard `_` | No action |
| Any other pattern (tuple, struct, slice, etc.) | Set `has_unsupported_params = true` |

**Body `let` bindings (from body tree, excluding closure bodies):**

| Form | Action |
|---|---|
| `let name = …;` or `let mut name = …;` simple identifier | Add `name` to `shadow_names` |
| Any other pattern | Set `has_unsupported_bindings = true` |

**Other body constructs (from body tree, excluding closure bodies):**

| Construct | Action |
|---|---|
| `for … in …` | Set `has_unsupported_bindings = true` |
| `if let …` | Set `has_unsupported_bindings = true` |
| `while let …` | Set `has_unsupported_bindings = true` |
| `match …` | Set `has_unsupported_bindings = true` |
| `use` declaration | Set `has_function_body_use = true` |

### 7.4 Per-call resolution policy

For a bare call `foo()` inside function `F` (not inside a closure body):

| Condition (checked in order) | Result |
|---|---|
| `has_function_body_use = true` | `UnresolvedCall { FunctionBodyImport }`. Stop. |
| `has_unsupported_bindings = true` | `UnresolvedCall { UnsupportedBindingForm }`. Stop. |
| `has_unsupported_params = true` | `UnresolvedCall { UnsupportedBindingForm }`. Stop. |
| `callee_name` ∈ `shadow_names` | `UnresolvedCall { PossibleLocalShadow }`. Stop. |
| Qualified call: `path_prefix[0]` ∈ `shadow_names` | `UnresolvedCall { PossibleLocalShadow }`. Stop. |
| None of the above | Proceed to Rules 1–3 |

---

## 8. `RawCallSite`

```rust
pub struct RawCallSite {
    pub callee_name: String,
    pub path_prefix: Vec<String>,
    pub path_anchor: PathAnchor,
    pub call_kind: CallKind,
    pub receiver_is_self: bool,
    pub scope_id: ScopeId,
    pub inside_closure: bool,
    pub start_line: u32,    // 1-based (tree-sitter row + 1)
    pub start_col:  u32,    // 1-based (tree-sitter column + 1)
    pub end_line:   u32,
    pub end_col:    u32,
}

pub enum PathAnchor {
    None,           // bare call: foo()
    Crate,          // crate::a::foo()
    SelfMod,        // self::foo()
    Super(u8),      // super::foo() — u8 = number of super segments
    LocalMod,       // first segment is a locally known module
    ModuleAlias,    // first segment resolved via ModuleAliasEntry
    Unknown,        // multi-segment, first segment unrecognised
}

pub enum CallKind { Free, Method, Complex }
```

---

## 9. Free-function call resolution

### 9.1 Shadow and body-analysis checks (Rule 0)

Applied before all other rules:

1. `inside_closure` → `InsideClosure`. Stop.
2. `has_function_body_use` → `FunctionBodyImport`. Stop.
3. `has_unsupported_bindings` or `has_unsupported_params` → `UnsupportedBindingForm`. Stop.
4. Bare call: `callee_name` ∈ `shadow_names` → `PossibleLocalShadow`. Stop.
5. Qualified call: `path_prefix[0]` ∈ `shadow_names` → `PossibleLocalShadow`. Stop.

### 9.2 `ResolutionContext`

```rust
pub struct ResolutionContext<'a> {
    pub crate_id: &'a CrateId,
    pub file: &'a str,
    pub file_ownership: &'a FileOwnership,
    pub calling_mod_path: &'a [String],
}
```

### 9.3 Resolution rules

**All rules exclude `is_local_fn = true` candidates from collection.**
All resolution is restricted to the caller's crate unless stated otherwise.
Module path matching is **exact**, not suffix-based.

**Rule 1 — Qualified call with explicit anchor:**

1. Resolve anchor to crate-relative module path prefix `M`:
   - `Crate` → `path_prefix` as given.
   - `SelfMod` → `calling_mod_path`.
   - `Super(n)` → pop `n` from `calling_mod_path`; `InvalidSuperPath` if insufficient.
   - `LocalMod` → `calling_mod_path + [path_prefix[0]]`.
   - `ModuleAlias` → look up `path_prefix[0]` in scope's `module_aliases`. Found and
     canonical is a known owned Conventional module: `M = canonical_mod_path`.
     Single-segment after alias only; multi-segment → `AliasPathTooComplex`.
     Duplicate → `DuplicateAlias`. Not found → `NotFound`.
   - `Unknown` → `UnanchoredQualifiedPath`. Stop.
2. `fn_name = callee_name`.
3. Collect `SymbolId`s: same Conventional crate, `fn_name == fn_name`,
   `impl_context == Free`, `mod_path == M` exactly, `is_local_fn == false`.
   - `OwnedBy(co)`: across all files owned by this crate.
   - `SharedBy` or `Unowned`: restricted to `file == calling_file`.
4. Zero → `NotFound`. One → `ResolvedEdge { UnambiguousFreeCall }`. Multiple → `Ambiguous`.

**Rule 2 — Bare call with module-scoped import:**

1. Look up `callee_name` in calling module's scope (no parent walk).
2. Found with `unresolvable_reason == None` → `M = ImportEntry.module_path`,
   `fn_name = ImportEntry.item_name`. Apply Rule 1 (Crate anchor).
3. Found with `unresolvable_reason != None` → `UnresolvableImport`.
4. Not found → Rule 3.

**Rule 3 — Bare call, same module:**

Candidate collection by context:

| Context | Candidates |
|---|---|
| `OwnedBy(co)`, `Conventional` | All files in this Conventional crate with `mod_path == calling_mod_path`, `is_local_fn == false` |
| `OwnedBy(co)`, `Heuristic` | Same file only (`file == calling_file`), `is_local_fn == false` |
| `SharedBy` | Same file only (`file == calling_file`), `is_local_fn == false` |
| `Unowned` | Same file only (`file == calling_file`), `is_local_fn == false` |

One → `ResolvedEdge`. Multiple → `Ambiguous`. Zero → `NotFound`.

No global-uniqueness rule.

---

## 10. Method-call resolution

### 10.1 Supported case

Five conditions simultaneously:

1. `receiver_is_self = true` (tree-sitter node kind `"self"` exactly — not chained).
2. Calling function's `impl_context = Inherent(T)`.
3. File is `OwnedBy(co)` with `co.crate_id.confidence == Conventional`.
4. `calling_mod_path` matches the impl block's module path.
5. Collect all `SymbolId`s: same Conventional crate, `fn_name = method_name`,
   `impl_context = Inherent(T)`, `mod_path == calling_mod_path` exactly,
   `is_local_fn == false`.

Result: Zero → `NotFound`. One → `ResolvedEdge { SelfMethodOnInherentImpl }`.
Multiple → `Ambiguous`.

### 10.2 All other method calls → always unresolved

| Situation | `UnresolvedReason` |
|---|---|
| Non-`self` receiver | `ReceiverTypeUnknown` |
| `self` inside `TraitImpl` | `ReceiverTypeUnknown` |
| `self` inside free function | `ReceiverTypeUnknown` |
| Chained receivers | `ReceiverTypeUnknown` |
| File is `SharedBy` | `SharedFileOwnership` |
| File is `Unowned` or `Heuristic` | `UnverifiedModuleOwnership` |
| Inside closure | `InsideClosure` |
| Zero methods matching | `NotFound` |
| Multiple methods matching | `Ambiguous` |

---

## 11. Data structures

### `ResolvedEdge`

```rust
pub struct ResolvedEdge {
    pub call_site_file:       String,
    pub call_site_start_line: u32,
    pub call_site_start_col:  u32,
    pub call_site_end_line:   u32,
    pub call_site_end_col:    u32,
    pub resolution_method:    ResolutionMethod,
}

pub enum ResolutionMethod {
    UnambiguousFreeCall,
    SelfMethodOnInherentImpl,
}
```

### `UnresolvedCall`

```rust
pub struct UnresolvedCall {
    pub caller_id:            SymbolId,
    pub call_site_file:       String,
    pub call_site_start_line: u32,
    pub call_site_start_col:  u32,
    pub call_site_end_line:   u32,
    pub call_site_end_col:    u32,
    pub callee_name:          String,
    pub path_prefix:          Vec<String>,
    pub call_kind:            CallKind,
    pub reason:               UnresolvedReason,
    pub candidates:           Vec<SymbolId>,
}

pub enum UnresolvedReason {
    Ambiguous,
    NotFound,
    ComplexCallee,
    UnresolvableImport,
    ReceiverTypeUnknown,
    InvalidSuperPath,
    UnverifiedModuleOwnership,
    SharedFileOwnership,
    CrossCrateCallNotSupported,
    NoCrateRootFound,
    AmbiguousModuleFile,
    ModuleFileNotFound,
    UnanchoredQualifiedPath,
    PossibleLocalShadow,
    HeuristicCrateRoot,
    DuplicateAlias,
    AliasPathTooComplex,
    InsideClosure,
    FunctionBodyImport,
    UnsupportedBindingForm,
    AmbiguousImportClassification,
}
```

### `FunctionNode`, `FunctionGraph`, `GraphBundle`

```rust
pub struct FunctionNode {
    pub id: SymbolId,
    pub start_line: u32,
    pub end_line: u32,
    pub is_local_fn: bool,
}

pub type FunctionGraph = DiGraph<FunctionNode, ResolvedEdge>;

pub struct GraphBundle {
    pub graph:            FunctionGraph,
    pub node_lookup:      BTreeMap<SymbolId, NodeIndex>,
    pub unresolved_calls: Vec<UnresolvedCall>,
    pub snapshot_ref:     String,
}
```

---

## 12. Graph construction order

```
Step 1.  git::list_rs_files(repo, ref)
         Excludes: tests/, examples/, benches/, build.rs.
         → sorted Vec<String>

Step 2.  Discover crate roots from file list (§3.2).
         → sorted Vec<CrateId>

Step 3.  For each CrateId (sorted):
           git::read_blob for crate root → parse ModDeclarations ONLY
           Run declaration-graph traversal (§4.3).
           Handle shared files (SharedBy).
         → BTreeMap<String, FileOwnership>

Step 4.  Resolve import path anchors (self::, super::) using
         finalized mod_paths.

Step 5.  For each file (sorted by path):
           For each CrateOwnership entry for that file (sorted by crate_id):
             git::read_blob → source text
             parse_file_full(source, crate_id, logical_mod_path)
             → Vec<FunctionDef>  [SymbolId.mod_path is FINAL;
                                  fn_def_index assigned in source-order pre-order;
                                  is_local_fn set for functions inside other fn bodies]
             → ScopeTree (module-level use declarations only)
             → Vec<RawCallSite>
             → per-function: { shadow_names, has_unsupported_bindings,
                                has_unsupported_params, has_function_body_use }

           For Unowned files: parse with CrateId::unowned(), mod_path = [].

Step 5b. Run import classification (§6.3) using finalized symbol table
         and ownership map. Update ImportEntry / ModuleAliasEntry in each Scope.

Step 6.  Collect ALL FunctionDefs. Sort by SymbolId (§5.4 ordering).
         Assign NodeIndex 0, 1, 2, … in that order.
         Insert FunctionNode for each (including is_local_fn).
         Build node_lookup: BTreeMap<SymbolId, NodeIndex>.

Step 7.  For each file (sorted), for each CrateOwnership context (sorted by crate_id),
         for each function (source-line order),
         for each RawCallSite (source-line order):
           Apply Rule 0 (§9.1), then §9.3 or §10.
           → push ResolvedEdge to graph, or UnresolvedCall to list.

Step 8.  Sort unresolved_calls by (caller_id, start_line, start_col).

Step 9.  Return GraphBundle.
```

**Safety guarantee:** `SymbolId.mod_path` is set in Step 5 from validated
`logical_mod_path`. Node and edge insertion (Steps 6–7) run after Step 5. No provisional
paths exist at any point.

---

## 13. Parallel-edge selection

When multiple `ResolvedEdge`s exist between the same `(caller_node, callee_node)`:

```rust
let best = graph
    .edges_connecting(caller, current)
    .min_by_key(|e| {
        let w = e.weight();
        (w.call_site_start_line, w.call_site_start_col,
         w.call_site_end_line,   w.call_site_end_col)
    })
    .unwrap();  // safe: at least one edge exists
```

Deterministic regardless of edge insertion order.

---

## 14. Impact traversal — two-pass shortest-path BFS

### 14.1 `CallStep`, `ImpactedFunction`, `ImpactResult`

```rust
pub struct CallStep {
    pub caller_id:            SymbolId,
    pub call_site_file:       String,
    pub call_site_start_line: u32,
    pub call_site_start_col:  u32,
    pub call_site_end_line:   u32,
    pub call_site_end_col:    u32,
}

pub struct ImpactedFunction {
    pub id: SymbolId,
    pub start_line: u32,
    pub end_line: u32,
    /// Caller-to-callee order. path[0] = impacted function.
    /// path[last] = direct caller of changed function.
    /// For A → B → C (C changed):
    ///   path[0] = CallStep { caller_id: A, A's call-site toward B }
    ///   path[1] = CallStep { caller_id: B, B's call-site toward C }
    /// The changed function (C) is NOT included in path_to_changed.
    pub path_to_changed: Vec<CallStep>,
}

pub struct ImpactResult {
    pub impacted:         Vec<ImpactedFunction>,   // sorted by id
    pub unresolved_calls: Vec<UnresolvedCall>,
    pub skipped_changed:  Vec<SkippedChanged>,
}
```

### 14.2 BFS algorithm — two-pass, correct propagation

#### Why a two-pass approach is needed

In a single-pass BFS that never re-enqueues, updating `pred_map` for an already-visited
node does not propagate improvements to that node's already-processed callers. The two-pass
approach solves this: Pass 1 computes correct shortest distances; Pass 2 sets labels in
order of increasing distance, so every predecessor's label is already final when a node
is processed.

#### Data structures

```rust
// Queue entry: (NodeIndex, queued_at_distance)
// A queue entry is STALE if dist[node] < queued_at_distance when dequeued.
frontier: VecDeque<(NodeIndex, u32)>

// dist[n] = minimum hop count from any changed node to n.
// Initialized to u32::MAX for all nodes.
dist: BTreeMap<NodeIndex, u32>

struct PredEntry {
    predecessor_node:    NodeIndex,
    path_dest:           NodeIndex,    // which changed node this path leads to
    path_length:         u32,
    call_site_file:      String,
    call_site_start_line: u32,
    call_site_start_col:  u32,
    call_site_end_line:   u32,
    call_site_end_col:    u32,
}

pred_map: BTreeMap<NodeIndex, PredEntry>
```

#### Pass 1 — Multi-source BFS for shortest distances

Initialize `dist[n] = u32::MAX` for all nodes.

Seed changed nodes in `SymbolId` sorted order:
```
for each changed NodeIndex c (sorted by graph[c].id):
    dist[c] = 0
    frontier.push_back((c, 0))
```

BFS loop:
```
while frontier not empty:
    (current, queued_dist) = frontier.pop_front()

    // STALE ENTRY CHECK: if the node has since been reached by a shorter path,
    // skip this entry. This is the precise stale-entry criterion.
    if dist[current] < queued_dist:
        continue

    d = dist[current]

    for caller in graph.neighbors_directed(current, Incoming)
                   .sorted_by(|a, b| graph[*a].id.cmp(&graph[*b].id)):
        if d + 1 < dist[caller]:
            dist[caller] = d + 1
            frontier.push_back((caller, d + 1))
            // May push duplicate entries; the stale check above handles them.
```

A node may be enqueued multiple times. Only the entry that arrives when
`dist[current] == queued_dist` is processed; all later arrivals are stale.

#### Pass 2 — Label-setting for tie-breaking

Collect all impacted nodes (those with `dist[n] < u32::MAX` and `n ∉ changed_set`).
Sort by `(dist[n], graph[n].id)` — ascending distance first, then `SymbolId`.

```
for each impacted node n in sorted order:
    best: Option<PredEntry> = None

    for pred_node in graph.neighbors_directed(n, Outgoing)
                     where dist[pred_node] == dist[n] - 1:
        // pred_node is a predecessor of n on a shortest path.
        // pred_node has already been processed in Pass 2 (smaller dist or same dist
        // but smaller SymbolId), so pred_map[pred_node].path_dest is final.

        dest = if pred_node in changed_set:
                   pred_node
               else:
                   pred_map[pred_node].path_dest

        best_edge = min_by_key (start_line, start_col, end_line, end_col)
                    over graph.edges_connecting(n, pred_node)

        candidate = PredEntry {
            predecessor_node: pred_node,
            path_dest:        dest,
            path_length:      dist[n],
            call_site_*:      best_edge.*,
        }

        best = Some(better_of(best, candidate))

    pred_map[n] = best.unwrap()
```

#### `better_of` comparator — four-level deterministic comparison

Given two `PredEntry` candidates `a` and `b`, `a` is preferred if:

```
1.  a.path_length < b.path_length
    (shorter path wins)

2.  a.path_length == b.path_length
    AND graph[a.path_dest].id < graph[b.path_dest].id
    (same length: smaller changed-root SymbolId wins)

3.  all equal so far
    AND (a.call_site_start_line, a.call_site_start_col)
        < (b.call_site_start_line, b.call_site_start_col)
    (same length and dest: earlier call-site wins)

4.  all equal so far
    AND graph[a.predecessor_node].id < graph[b.predecessor_node].id
    (same length, dest, call-site: smaller predecessor SymbolId wins)
```

If all four levels are equal, `a` and `b` are equivalent; keep `a`.

#### Why Pass 2 propagates correctly

Nodes are processed in `(dist, SymbolId)` order. When processing node `n` at distance
`k`, every predecessor at distance `k-1` has already been processed (smaller distance).
Every predecessor with the same distance `k-1` but smaller `SymbolId` has also been
processed. `pred_map[pred_node].path_dest` is therefore final for all predecessors when
`n` is processed. The optimal `path_dest` choice propagates through the entire chain.

#### Path reconstruction

```
path = []
cursor = N
while cursor ∉ changed_set:
    entry = pred_map[cursor]
    path.push(CallStep {
        caller_id:  graph[cursor].id,
        call_site_*: entry.*
    })
    cursor = entry.predecessor_node

// path is in caller-to-callee order. No reversal needed.
// For A → B → C (C changed):
//   cursor = A: push CallStep(A, A→B_loc), cursor = B
//   cursor = B: push CallStep(B, B→C_loc), cursor = C
//   C ∈ changed_set: stop
// Result: path = [CallStep(A, A→B_loc), CallStep(B, B→C_loc)]
```

**Consistency invariant:** `pred_map[N].path_dest` must equal `cursor` after reconstruction
terminates (i.e., `cursor` is the changed node). This can be verified in tests by checking
that the reconstructed path's final `cursor` matches `pred_map[N].path_dest`.

### 14.3 Determinism guarantees

| Data | Ordering |
|---|---|
| File enumeration | `BTreeSet` → sorted `Vec` |
| Crate discovery | Sorted `Vec<CrateId>` |
| `FileOwnership` map | `BTreeMap<String, FileOwnership>` |
| FunctionDef collection | Sorted by `SymbolId` before NodeIndex |
| `node_lookup` | `BTreeMap<SymbolId, NodeIndex>` |
| Edge insertion | Sorted file × crate context × source-line × col |
| `unresolved_calls` | Sorted by `(caller_id, start_line, start_col)` |
| Pass 1 BFS seeding | `SymbolId` sorted order |
| Pass 1 BFS neighbor processing | Sorted by `SymbolId` |
| `dist` map | `BTreeMap<NodeIndex, u32>` |
| Pass 2 node processing | `(dist, SymbolId)` ascending |
| Pass 2 tie-breaking | Path length → dest SymbolId → call-site → predecessor SymbolId |
| `pred_map` | `BTreeMap<NodeIndex, PredEntry>` |
| Multiple edges same pair | Min `(start_line, start_col, end_line, end_col)` |
| `impacted` output | Sorted by `ImpactedFunction.id` |
| `skipped_changed` | Sorted by `(file, fn_name)` |

---

## 15. Phase 1 changed-function integration

### 15.1 `ChangedFunctionRef`

```rust
pub struct ChangedFunctionRef {
    pub fn_name:    String,
    pub file:       String,    // from FileDiff.new_path (new side) or old_path (old side)
    pub start_line: u32,
    pub end_line:   u32,
    pub side:       DiffSide,
}
pub enum DiffSide { Old, New }
```

Produced by calling Phase 1 functions directly — no signature changes:
`get_changed_files` → `read_blob` → `extract_functions` → `find_changed_functions`.

### 15.2 Matching to `SymbolId`

For `side = New`:

**Step A — Exact match:** `file == ref.file` AND `fn_name == ref.fn_name` AND
`FunctionDef.start_line == ref.start_line`.
- One match → `Confirmed`.
- Multiple → `Ambiguous` (report all candidates; never pick one).
- Zero → Step B.

**Step B — Line-shift match:** `file == ref.file` AND `fn_name == ref.fn_name`.
- One match → `Probable`.
- Multiple → `Ambiguous`.
- Zero → `NotFound`.

For `side = Old`: always `NotFound` → `SkippedChanged { FunctionDeletedOrMoved }`.

### 15.3 `SkippedChanged`

```rust
pub struct SkippedChanged {
    pub fn_name:    String,
    pub file:       String,
    pub side:       DiffSide,
    pub reason:     SkippedReason,
    pub candidates: Vec<SymbolId>,
}

pub enum SkippedReason {
    FunctionDeleted,
    FileDeleted,
    FunctionDeletedOrMoved,
    AmbiguousMatch,
    CrateNotDiscovered,
    ModuleOwnershipUnverified,
}
```

---

## 16. Module responsibilities

```
parser.rs   owns: CrateId, CrateConfidence, SymbolId, ImplContext,
                  FunctionDef (including is_local_fn), ScopeId, Scope,
                  ImportEntry, ModuleAliasEntry, ImportUnresolvableReason,
                  RawCallSite, CallKind, PathAnchor,
                  ModDeclaration, ModuleResolutionStatus,
                  parse_file_full(), build_scope_tree()

git.rs      Phase 1 (unchanged) + list_rs_files()

diff.rs     Phase 1 (unchanged)

graph.rs    imports: parser.rs, git.rs
            owns: CrateOwnership, FileOwnership, ResolutionContext,
                  FunctionNode, ResolvedEdge, ResolutionMethod,
                  UnresolvedCall, UnresolvedReason,
                  FunctionGraph, GraphBundle, PredEntry,
                  normalize_type_repr(), discover_crate_roots(),
                  resolve_module_ownership(), build_graph()

impact.rs   imports: graph.rs, parser.rs, diff.rs
            owns: ChangedFunctionRef, DiffSide, MatchResult,
                  ImpactResult, ImpactedFunction, CallStep,
                  SkippedChanged, SkippedReason,
                  build_changed_refs(), find_impacted()

main.rs     imports: all modules; owns CLI, Phase 2 output section, --no-graph flag
```

Dependency order: `parser` ← `git` ← `diff` ← `graph` ← `impact` ← `main`. No cycles.

---

## 17. Implementation steps

### Step 2a — `parser.rs` extensions + `Cargo.toml`

Add `petgraph = "0.6"`. Add all `parser.rs`-owned types (§16). Implement `parse_file_full`,
`build_scope_tree`.

No dependency on `graph.rs` or `impact.rs`. Independently compilable.

Tests (by explicit ID):
- P1–P16 plus P4b and P11b: **18 tests**
- P-NL1–P-NL2: **2 tests**
- C1–C14: **14 tests**
- I1–I10: **10 tests**
- Mod1–Mod11 plus Mod-Bin1–Mod-Bin2: **13 tests**
- Sh1–Sh10: **10 tests**
- Al1–Al9: **9 tests**

**Step 2a subtotal: 18 + 2 + 14 + 10 + 13 + 10 + 9 = 76 parser tests.**

Run `cargo check`, `cargo test`.

### Step 2b — `git.rs` extension

Add `list_rs_files`.

Tests: L1–L2 = **2 tests**.

Run `cargo check`, `cargo test`.

### Step 2c — `graph.rs`

Implement all graph types, `discover_crate_roots`, `resolve_module_ownership`,
`build_graph`. Depends on Steps 2a + 2b.

Tests:
- G1–G13: **13 tests**
- R1–R10: **10 tests**
- M1–M8: **8 tests**
- GI1–GI23: **23 tests**

**Step 2c subtotal: 13 + 10 + 8 + 23 = 54 tests.**

Run `cargo check`, `cargo test`.

### Step 2d — `impact.rs`

Implement `build_changed_refs`, `find_impacted`. Depends on Step 2c.

Tests: IP1–IP20 = **20 tests**.

Run `cargo check`, `cargo test`.

### Step 2e — `main.rs` wiring + end-to-end

Add `--no-graph` flag. Wire `build_graph` and `find_impacted` into `run()`. Add Phase 2
output section. Run `cargo fmt`, `cargo check`, `cargo test`. Run against
`D:\Rust\Samples\ChangeLensDemo`.

**Total new tests: 76 + 2 + 54 + 20 = 152.**
**28 existing Phase 1 tests preserved.**
**Grand total: 180 tests.**

---

## 18. Complete test plan

### `parser.rs` — function and impl extraction (P1–P16, P4b, P11b = 18 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| P1 | `free_fn_free_context` | `fn foo()` at top level | `impl_context = Free` |
| P2 | `inherent_impl_method` | `impl Foo { fn bar() }` | `Inherent("Foo")` |
| P3 | `trait_impl_method` | `impl Display for Foo { fn fmt() }` | `TraitImpl { "Display", "Foo" }` |
| P4 | `two_trait_impls_distinct` | `impl Display for Foo { fn fmt }` and `impl Debug for Foo { fn fmt }` | Two distinct `SymbolId`s (different `fn_def_index`) |
| P4b | `two_inherent_blocks_same_type` | `impl Foo { fn a() }` then `impl Foo { fn b() }` | Both have `Inherent("Foo")`; different `fn_def_index`; both are distinct nodes |
| P5 | `inherent_vs_trait_distinct` | `impl Foo { fn fmt }` and `impl Display for Foo { fn fmt }` | Two distinct `SymbolId`s |
| P6 | `generic_inherent_distinct` | `impl Container<u32>` and `impl Container<String>` with same method | Two distinct `SymbolId`s |
| P7 | `generic_trait_impl` | `impl Into<u32> for Foo { fn into }` | `TraitImpl { "Into<u32>", "Foo" }` |
| P8 | `impl_generic_param_absent` | `impl<T> Container<T> { fn get }` | `Inherent("Container<T>")` |
| P9 | `lifetime_stripped` | `impl<'a> Wrapper<'a, T> { fn new }` | `Inherent("Wrapper<T>")` |
| P10 | `inline_mod_path` | `mod foo { fn bar() }` | `mod_path = ["foo"]` |
| P11 | `nested_mod_path` | `mod a { mod b { fn c() } }` | `mod_path = ["a","b"]` |
| P11b | `fn_def_index_monotone_across_all_defs` | `fn first(){}` then `impl Foo { fn second(){} fn third(){} }` then `fn fourth(){}` | `fn_def_index` values = 0, 1, 2, 3 in source order |
| P12 | `crate_id_propagated` | parse with `CrateId { "src/lib.rs", Conventional }` | `SymbolId.crate_id == given` |
| P13 | `duplicate_free_fn_distinct_symbols` | Two `fn process()` at same module level in one file | Two distinct `SymbolId`s with different `fn_def_index` |
| P14 | `duplicate_method_distinct_symbols` | Two `fn save()` inside `impl Foo` | Two distinct `SymbolId`s with different `fn_def_index` |
| P15 | `unowned_symbol_uses_sentinel_crate_id` | File parsed as Unowned | `SymbolId.crate_id == CrateId::unowned()`; `mod_path = []` |
| P16 | `fn_def_index_not_zero_for_non_first_fn` | File with `fn a(){}` then `fn b(){}` | `fn_def_index` of `b` = 1, not 0 |

*Total: 18 tests (P1–P16 + P4b + P11b).*

### `parser.rs` — nested local function detection (P-NL = 2 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| P-NL1 | `nested_local_fn_flagged` | `fn outer() { fn inner() {} }` | `inner` has `is_local_fn = true`; `outer` has `is_local_fn = false` |
| P-NL2 | `nested_local_fn_excluded_from_candidates` | `fn outer() { fn helper() {} }` with call `helper()` in another top-level function | `helper` is `is_local_fn = true`; not returned as candidate; call → `NotFound` |

*Adding 2 nested-local tests to Step 2a: 74 + 2 = 76 parser tests.*

### `parser.rs` — call site extraction (C1–C14 = 14 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| C1 | `bare_free_call` | `fn a() { b(); }` | `CallKind::Free, anchor None, callee "b", inside_closure: false` |
| C2 | `crate_anchored` | `crate::a::b::foo()` | `anchor Crate, prefix ["a","b"], callee "foo"` |
| C3 | `self_anchored` | `self::foo()` | `anchor SelfMod` |
| C4 | `super_anchored` | `super::foo()` | `anchor Super(1)` |
| C5 | `unknown_first_segment` | `a::b::foo()` where `a` unrecognised | `anchor Unknown` |
| C6 | `local_mod_first_segment` | `inner::foo()` where `mod inner { }` in scope | `anchor LocalMod` |
| C7 | `self_method_receiver` | `self.bar()` | `receiver_is_self: true, CallKind::Method` |
| C8 | `non_self_receiver` | `service.save()` | `receiver_is_self: false` |
| C9 | `chained_receiver` | `self.inner.method()` | `receiver_is_self: false` |
| C10 | `identifier_as_value` | `let f = foo;` | empty `Vec` |
| C11 | `scope_id_assigned` | Call inside `mod inner { fn f() { bar(); } }` | `scope_id` matches inner's scope, not parent |
| C12 | `call_site_location` | Call at source line 5, col 4 | `start_line=5, start_col=4` |
| C13 | `two_calls_same_line` | `a(); b();` on one line | Two `RawCallSite`s with different `start_col` |
| C14 | `call_inside_closure_flagged` | `fn f() { let g = \|\| { foo(); }; }` | `foo()` has `inside_closure: true` |

*Total: 14 tests.*

### `parser.rs` — import scope (I1–I10 = 10 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| I1 | `crate_import_separate_fields` | `use crate::a::b::foo` | `local_name: "foo"`, `module_path: ["a","b"]`, `item_name: "foo"` |
| I2 | `renamed_fn_import` | `use crate::a::foo as run` (foo validated as fn) | `ImportEntry { "run", ["a"], "foo" }` |
| I3 | `glob_unresolvable` | `use crate::a::*` | `unresolvable_reason: GlobImport` |
| I4 | `self_import` | In scope `["x"]`: `use self::foo` | `module_path: ["x"]`, `item_name: "foo"` |
| I5 | `super_import` | In scope `["a","b"]`: `use super::foo` | `module_path: ["a"]`, `item_name: "foo"` |
| I6 | `nested_use_tree` | `use crate::a::{foo, bar}` | Two `ImportEntry`s each with correct separate fields |
| I7 | `child_not_inherit_parent` | `use crate::x::f` at lib root; `mod child { fn g() { f(); } }` | `f` NOT in child's scope |
| I8 | `explicit_module_alias` | `use crate::services as svc` (services is known module) | `ModuleAliasEntry { "svc", ["services"] }` |
| I9 | `function_body_use_detected` | `use` inside function body | `has_function_body_use = true` for that function |
| I10 | `ambiguous_unaliased_import` | `use crate::a::b` where `b` is both fn and module | `ModuleAliasEntry`; bare `b()` → `AmbiguousImportClassification` |

*Total: 10 tests.*

### `parser.rs` — shadowing (Sh1–Sh10 = 10 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| Sh1 | `parameter_shadow` | `fn run(save: fn()) { save(); }` | `PossibleLocalShadow` |
| Sh2 | `immediate_let_shadow` | `fn run() { let save = \|\| {}; save(); }` | `PossibleLocalShadow` |
| Sh3 | `nested_block_let_shadow` | `fn run() { { let save = 1; } save(); }` | `PossibleLocalShadow` |
| Sh4 | `no_shadow` | `fn run() { save(); }` with no local `save` | No shadow; proceeds to resolution |
| Sh5 | `closure_param_not_outer_shadow` | `fn run() { let _ = \|save: fn()\| { save(); }; }` | Inner `save` NOT in outer `shadow_names` |
| Sh6 | `for_loop_unsupported_binding` | `fn run() { for x in items { foo(); } }` | `has_unsupported_bindings = true`; `foo()` → `UnsupportedBindingForm` |
| Sh7 | `if_let_unsupported_binding` | `fn run() { if let Some(x) = val { foo(); } }` | `has_unsupported_bindings = true`; `foo()` → `UnsupportedBindingForm` |
| Sh8 | `destructuring_let_unsupported` | `fn run() { let (a, b) = pair; a(); }` | `has_unsupported_bindings = true`; `a()` → `UnsupportedBindingForm` |
| Sh9 | `unsupported_param_pattern` | `fn run((a, b): (i32, i32)) { a(); }` | `has_unsupported_params = true`; `a()` → `UnsupportedBindingForm` |
| Sh10 | `closure_param_shadowing_import` | `fn outer() { let _ = \|save: fn()\| { save(); }; }` with `use crate::x::save` in module scope | `save()` inside closure → `InsideClosure` (not `PossibleLocalShadow`) |

*Total: 10 tests.*

### `parser.rs` — module declaration (Mod1–Mod11 + Mod-Bin1 + Mod-Bin2 = 13 tests)

Each row shows complete derivation. All candidate paths are complete repo-relative paths.

| ID | Declaring file | `root_dir` | `M` at decl site | `name` | Derivation | Candidate `.rs` | Candidate `mod.rs` | Status |
|---|---|---|---|---|---|---|---|---|
| Mod1 | `src/lib.rs` | `src/` | `[]` | `engine` | `src/`+`engine` | `src/engine.rs` | `src/engine/mod.rs` | Resolved |
| Mod2 | `src/main.rs` | `src/` | `[]` | `engine` | `src/`+`engine` | `src/engine.rs` | `src/engine/mod.rs` | Resolved |
| Mod3 | `src/engine.rs` (owned `["engine"]`) | `src/` | `["engine"]` | `core` | `src/`+`engine/`+`core` | `src/engine/core.rs` | `src/engine/core/mod.rs` | Resolved |
| Mod4 | `src/engine/mod.rs` (owned `["engine"]`) | `src/` | `["engine"]` | `core` | `src/`+`engine/`+`core` | `src/engine/core.rs` | `src/engine/core/mod.rs` | Same as Mod3 |
| Mod5 | `src/engine/core.rs` (owned `["engine","core"]`) | `src/` | `["engine","core"]` | `utils` | `src/`+`engine/`+`core/`+`utils` | `src/engine/core/utils.rs` | `src/engine/core/utils/mod.rs` | Resolved |
| Mod6 | `src/lib.rs` | `src/` | `["outer"]` (inline `mod outer {}`) | `inner` | `src/`+`outer/`+`inner` | `src/outer/inner.rs` | `src/outer/inner/mod.rs` | Resolved |
| Mod7 | `src/lib.rs` | `src/` | `["a","b"]` (inline `mod a { mod b {} }`) | `c` | `src/`+`a/`+`b/`+`c` | `src/a/b/c.rs` | `src/a/b/c/mod.rs` | Resolved |
| Mod8 | `src/engine.rs` (owned `["engine"]`) | `src/` | `["engine","utils"]` (inline `mod utils {}`) | `helpers` | `src/`+`engine/`+`utils/`+`helpers` | `src/engine/utils/helpers.rs` | `src/engine/utils/helpers/mod.rs` | Resolved |
| Mod9 | `src/engine/mod.rs` (owned `["engine"]`) | `src/` | `["engine","utils"]` (inline `mod utils {}`) | `helpers` | `src/`+`engine/`+`utils/`+`helpers` | `src/engine/utils/helpers.rs` | `src/engine/utils/helpers/mod.rs` | Same as Mod8 |
| Mod10 | `src/lib.rs` | `src/` | `[]` | `engine` (both `.rs` and `mod.rs`) | — | — | — | `AmbiguousModuleFile` |
| Mod11 | `src/lib.rs` | `src/` | `[]` | `missing` | — | — | — | `FileNotFound` |
| Mod-Bin1 | `src/bin/worker.rs` | `src/bin/` | `[]` | `utils` | `src/bin/`+`utils` | `src/bin/utils.rs` | `src/bin/utils/mod.rs` | Resolved (compiler-verified) |
| Mod-Bin2 | `src/bin/worker.rs` | `src/bin/` | `["net"]` (inline `mod net {}`) | `http` | `src/bin/`+`net/`+`http` | `src/bin/net/http.rs` | `src/bin/net/http/mod.rs` | Resolved |

*Total: 13 tests.*

### `parser.rs` — module alias (Al1–Al9 = 9 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| Al1 | `explicit_module_alias_known_module` | `use crate::services as svc` (services is known module) | `ModuleAliasEntry { "svc", ["services"] }` |
| Al2 | `explicit_fn_alias_known_fn` | `use crate::svc::save as s` (save is fn) | `ImportEntry { "s", ["svc"], "save" }` |
| Al3 | `explicit_alias_ambiguous` | `use crate::a::b as x` (b is both fn and module) | `AmbiguousImportClassification` |
| Al4 | `nested_tree_with_alias` | `use crate::{a::foo as f, b::bar}` | `ImportEntry { "f", ["a"], "foo" }` and `ImportEntry { "bar", ["b"], "bar" }` |
| Al5 | `single_level_alias_resolves` | `use crate::svc as s; s::save()` | `ModuleAlias` anchor; `M=["svc"]`; `fn_name="save"` |
| Al6 | `duplicate_alias_unresolved` | `use crate::a as x; use crate::b as x; x::foo()` | `UnresolvedCall { DuplicateAlias }` |
| Al7 | `alias_shadowed_by_let` | `fn f() { let svc = 1; svc::method(); }` | `PossibleLocalShadow` for `svc` |
| Al8 | `multi_segment_alias_too_complex` | `use crate::a as x; x::b::foo()` | `UnresolvedCall { AliasPathTooComplex }` |
| Al9 | `unaliased_import_fn_only` | `use crate::a::foo` (foo is fn; `["a","foo"]` not an owned module) | `ImportEntry { "foo", ["a"], "foo" }` |

*Total: 9 tests.*

**Revised Step 2a total: 18 (P) + 2 (P-NL) + 14 (C) + 10 (I) + 13 (Mod) + 10 (Sh) + 9 (Al) = 76 parser tests.**

### `git.rs` — `list_rs_files` (L1–L2 = 2 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| L1 | `returns_sorted_rs_paths` | `b.rs`, `a.rs`, `sub/c.rs` committed | `["a.rs","b.rs","sub/c.rs"]` |
| L2 | `ignores_working_tree` | File added on disk, not committed | Not in result |

### `graph.rs` — node identity (G1–G13 = 13 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| G1 | `same_name_different_files` | `fn process()` in `a.rs` and `b.rs` | 2 nodes |
| G2 | `same_name_different_mods` | `mod x { fn foo }` and `mod y { fn foo }` | 2 nodes |
| G3 | `generic_inherent_distinct` | `impl Container<u32>` and `impl Container<String>` with same method | 2 nodes |
| G4 | `two_trait_impls_distinct` | `impl Display + impl Debug` for same type, same method | 2 nodes (different `fn_def_index`) |
| G5 | `inherent_vs_trait_distinct` | `impl Foo { fn fmt }` and `impl Display for Foo { fn fmt }` | 2 nodes |
| G6 | `same_method_different_types` | `impl A { fn save }` and `impl B { fn save }` | 2 nodes |
| G7 | `graph_stable_across_runs` | Build from same commit twice | Identical `(SymbolId, NodeIndex)` pairs |
| G8 | `working_tree_independent` | Dirty working tree; build at SHA | Identical to clean run |
| G9 | `two_crate_roots_distinct` | `src/lib.rs` and `src/main.rs` both define `fn process` | 2 nodes different `crate_id`; no edges between them |
| G10 | `heuristic_root_no_cross_edges` | Deeply nested `lib.rs` as heuristic root | No `ResolvedEdge` to/from it |
| G11 | `duplicate_free_fn_produces_ambiguous` | Two `fn process()` at same module level, one calls `process()` | `UnresolvedCall { Ambiguous }` with 2 candidates |
| G12 | `duplicate_method_produces_ambiguous` | Two `fn save()` inside `impl Foo`, call `self.save()` | `UnresolvedCall { Ambiguous }` with 2 candidates |
| G13 | `unowned_file_has_unowned_crate_id` | Function in Unowned file | `SymbolId.crate_id == CrateId::unowned()`; `mod_path = []` |

### `graph.rs` — free-function resolution (R1–R10 = 10 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| R1 | `same_module_resolved` | One `fn helper`; called in same module | `ResolvedEdge { UnambiguousFreeCall }` |
| R2 | `ambiguous_free_call_two_distinct_nodes` | Two `fn helper` in same module path, different files | `UnresolvedCall { Ambiguous }` with 2 distinct `SymbolId` candidates |
| R3 | `crate_anchored_resolved` | `crate::util::helper()` to one definition | `ResolvedEdge` |
| R4 | `self_anchored_resolved` | `self::foo()` within `mod inner` | `ResolvedEdge` |
| R5 | `super_anchored_resolved` | `super::foo()` from `mod child` | `ResolvedEdge` |
| R6 | `import_renamed_resolves_to_original` | `use crate::a::foo as run; run()` (foo validated as fn) | `ResolvedEdge` to `SymbolId { fn_name: "foo", mod_path: ["a"] }` |
| R7 | `glob_unresolvable` | `use crate::a::*; foo()` | `UnresolvedCall { UnresolvableImport }` |
| R8 | `unrelated_module_not_resolved` | `foo()` in unrelated module, no import | `UnresolvedCall { NotFound }` |
| R9 | `unanchored_path_unresolved` | `a::b::foo()` with unknown first segment | `UnresolvedCall { UnanchoredQualifiedPath }` |
| R10 | `closure_call_unresolved` | Call inside `\|\| { foo() }` | `UnresolvedCall { InsideClosure }` |

### `graph.rs` — method resolution (M1–M8 = 8 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| M1 | `self_method_resolved_inherent` | `impl Foo { fn a(&self) { self.b() } fn b(&self) {} }` same module | `ResolvedEdge { SelfMethodOnInherentImpl }` |
| M2 | `non_self_unresolved` | `svc.save()` | `UnresolvedCall { ReceiverTypeUnknown }` |
| M3 | `self_in_trait_impl_unresolved` | `self.helper()` inside `impl Display for Foo` | `UnresolvedCall { ReceiverTypeUnknown }` |
| M4 | `chained_self_unresolved` | `self.inner.method()` | `UnresolvedCall { ReceiverTypeUnknown }` |
| M5 | `same_name_different_modules_no_cross` | `mod db { impl Service { fn save } }` and `mod log { impl Service { fn save } }` | Only `db::Service::save` reachable from `db` method call |
| M6 | `self_method_notfound` | `self.nonexistent()` | `UnresolvedCall { NotFound }` |
| M7 | `self_method_in_shared_file` | `self.method()` inside `SharedBy` file | `UnresolvedCall { SharedFileOwnership }` |
| M8 | `duplicate_method_in_impl_produces_ambiguous` | Two `fn save()` inside `impl Foo`; `self.save()` | `UnresolvedCall { Ambiguous }` with 2 candidates |

### `graph.rs` — integration tests (GI1–GI23 = 23 tests)

| ID | Test name | Key assertion |
|---|---|---|
| GI1 | `lib_and_main_separate_crates` | Both define `fn process`; 2 nodes different `crate_id`; no cross-edges |
| GI2 | `workspace_two_packages_no_cross` | Same-named fns in two workspace packages; never connected |
| GI3 | `import_renamed_resolves_to_original` | `use crate::util::helper as h; h()` | `ResolvedEdge` to `SymbolId { fn_name: "helper", mod_path: ["util"] }` |
| GI4 | `nested_mod_import_scopes_isolated` | `mod a { use crate::x::foo; }` and `mod b { use crate::y::foo; }` | Each resolves to its own scope's target |
| GI5 | `parent_import_not_in_child` | `use crate::x::f` at lib root; `mod child { fn g() { f(); } }` | `NotFound` in child |
| GI6 | `unsupported_binding_all_bare_calls_unresolved` | `fn run() { for x in v { foo(); } }` | `foo()` → `UnsupportedBindingForm`; zero `ResolvedEdge`s |
| GI7 | `function_body_use_all_bare_calls_unresolved` | `fn run() { use crate::x::foo; foo(); }` | `foo()` → `FunctionBodyImport`; zero `ResolvedEdge`s |
| GI8 | `out_of_line_mod_resolved` | lib → `mod engine;` → `src/engine.rs` has `fn process` | `mod_path=["engine"]`; call resolves |
| GI9 | `nested_out_of_line_chain` | lib → engine.rs → `mod core;` → `src/engine/core.rs` has `fn run` | `mod_path=["engine","core"]`; resolves |
| GI10 | `inline_then_out_of_line_correct_path` | `mod outer { mod inner; }` in lib.rs; `src/outer/inner.rs` exists | `inner.mod_path=["outer","inner"]`; candidates were `src/outer/inner.rs` and `src/outer/inner/mod.rs` |
| GI11 | `unused_file_unowned` | `src/unused.rs` exists, no `mod unused;` | `Unowned`; `CrateId::unowned()`; no cross-file edges |
| GI12 | `ambiguous_module_file_unresolved` | Both `src/engine.rs` and `src/engine/mod.rs` present | `AmbiguousModuleFile` |
| GI13 | `same_named_types_no_cross` | `mod db { impl Service { fn save } }` and `mod log { impl Service { fn save } }` | Only `db::Service::save` reachable from `db` method call |
| GI14 | `dirty_working_tree_independent` | Commit, overwrite on disk, build at SHA | Identical to clean run |
| GI15 | `deleted_function_in_skipped` | Phase 1 identifies function absent from target graph | `SkippedChanged { FunctionDeleted }` |
| GI16 | `deterministic_across_runs` | Build + impact twice from same commit | Identical results |
| GI17 | `standard_cargo_layout` | `src/lib.rs` (declares `mod engine;`), `src/main.rs`, `src/engine.rs`, `src/bin/worker.rs`, `src/unused.rs` | lib and main are distinct crates; engine owned by lib; worker is third crate; unused is Unowned |
| GI18 | `shared_file_per_crate_identity` | lib and main both declare `mod shared;` → same `src/shared.rs` | `SharedBy`; child owned separately per crate; no cross-crate edges |
| GI19 | `two_unowned_files_no_cross_resolution` | `unused_a.rs` has `fn helper`; `unused_b.rs` has `fn helper`; call `helper()` in `unused_a.rs` | Never resolves to `unused_b.rs::helper`; `file == calling_file` guard enforced |
| GI20 | `closure_call_in_owned_file_unresolved` | `fn f() { let g = \|\| { helper(); }; }` with `helper` in same module | `InsideClosure`; zero `ResolvedEdge`s |
| GI21 | `single_level_module_alias_resolves` | `use crate::svc as s; s::save()` with one `fn save` at `crate::svc` | `ResolvedEdge` to `save`'s `SymbolId` |
| GI22 | `unsupported_param_pattern_all_calls_unresolved` | `fn f((a, b): (i32, i32)) { a(); }` | `has_unsupported_params = true`; `a()` → `UnsupportedBindingForm`; zero `ResolvedEdge`s |
| GI23 | `heuristic_root_rule3_no_cross_file` | Heuristic crate with two files each having `fn helper`; call `helper()` in first file | Rule 3 restricted to same file; `helper` from second file is NOT a candidate; result is same-file match only or `NotFound` |

### `impact.rs` (IP1–IP20 = 20 tests)

| ID | Test name | Scenario | Expected |
|---|---|---|---|
| IP1 | `direct_caller_impacted` | `A→B`; B changed | A impacted; `path=[CallStep(A, A→B_loc)]` |
| IP2 | `transitive_caller_impacted` | `A→B→C`; C changed | A and B impacted |
| IP3 | `exact_path_a_b_c` | `A→B→C`; C changed | `path=[CallStep(A,loc_A→B), CallStep(B,loc_B→C)]`; exact field values verified; `pred_map[A].path_dest` = C's NodeIndex |
| IP4 | `non_caller_not_impacted` | `D→E`; B changed | D not in `impacted` |
| IP5 | `changed_excluded` | B changed | B not in `impacted` |
| IP6 | `mutual_recursion_terminates` | `A→B→A`; A changed | B impacted; terminates without infinite loop |
| IP7 | `self_loop_terminates` | `A→A`; A changed | `impacted` empty; terminates |
| IP8 | `empty_changed_list` | No changed functions | `impacted` empty |
| IP9 | `unresolved_not_propagated` | C has only `UnresolvedCall` to B; B changed | C not in `impacted` |
| IP10 | `impact_sorted_deterministically` | Multiple impacted | sorted by `SymbolId` |
| IP11 | `multiple_callers_deterministic` | B and D both call C; C changed | Both impacted; order stable across runs |
| IP12 | `multiple_call_sites_minimum_line` | A calls B at lines 5 and 20; B changed | `call_site_start_line=5` in A's `CallStep` |
| IP13 | `two_calls_same_line_minimum_col` | A calls B at line 5 col 4 and line 5 col 10 | `call_site_start_col=4` in A's `CallStep` |
| IP14 | `ambiguous_match_in_skipped` | Two `fn foo` in same file; `foo` in changed list | `SkippedChanged { AmbiguousMatch }` with both candidates |
| IP15 | `line_shifted_function_matches` | Function moved 3 lines; name+file match, one candidate | `MatchResult::Probable`; impacted if reachable |
| IP16 | `shortest_path_wins` | `A→C` direct and `A→B→C`; C changed | A's `path_to_changed` has length 1 (direct) |
| IP17 | `tie_breaking_smallest_symbol_id` | `A→B` and `A→C`; B and C both changed, same distance | A's `path_dest` is whichever of B, C has smaller `SymbolId` |
| IP18 | `multi_level_interleaving_propagates` | `A→B→D` and `A→C→D`; D changed; B has smaller `SymbolId` than C | A's path goes through B; `CallStep(A,A→B_loc)` and `CallStep(B,B→D_loc)` |
| IP19 | `stale_entry_skipped_correctly` | Graph where a node is enqueued twice at different distances | Stale entry at higher distance is skipped; shorter path is used |
| IP20 | `predecessor_symbolid_tiebreak` | `A→B→D` and `A→C→D`; D changed; B and C same distance; same `path_dest`; same call-site; B has smaller `SymbolId` | `pred_map[A].predecessor_node` = B's NodeIndex |

---

## 19. Consistency audit

| Check | Status |
|---|---|
| F6–F9 and Mod6–Mod9 show every directory component in derivation | ✓ All rows show `src/`+segment/segment/name explicitly |
| F8: `src/engine/utils/helpers.rs` derived from `src/`+`engine/`+`utils/`+`helpers` | ✓ |
| Mod-Bin1 and Mod-Bin2 show `src/bin/worker.rs` has `root_dir = src/` | ✓ §3.2 and Mod-Bin1/2 |
| Nested local functions: `is_local_fn = true`; excluded from candidates | ✓ §5.3, §5.6, §9.3 all rules; P-NL1, P-NL2 |
| `fn_def_index` is never "always 0" — P16 tests this explicitly | ✓ §5.2, P16 |
| BFS stale-entry check: `dist[current] < queued_dist` → skip | ✓ §14.2 Pass 1; IP19 |
| `better_of` has four explicit levels including predecessor `SymbolId` | ✓ §14.2; IP20 |
| `path_dest` consistency invariant defined and stated | ✓ §14.2 path reconstruction section |
| Test counts: P(18+2)+C(14)+I(10)+Mod(13)+Sh(10)+Al(9) = 76; G(13)+R(10)+M(8)+GI(23) = 54; IP(20); L(2) | ✓ 76+2+54+20 = 152 |
| `ImportEntry` stores `module_path` and `item_name` separately | ✓ §6.1 |
| `use crate::a::foo as run` (foo is fn) → `ImportEntry` only | ✓ §6.3 Form A; I2, Al2 |
| `use crate::a::b as x` (b is module) → `ModuleAliasEntry` only | ✓ §6.3 Form B; Al1, I8 |
| Ambiguous classification → `AmbiguousImportClassification` | ✓ §6.3; Al3, I10 |
| SharedBy within-file: same-file candidates; method → `SharedFileOwnership` | ✓ §4.2, §10.1; GI18 |
| Unowned files: `CrateId::unowned()`; same-file candidates only | ✓ §5.5, §9.3; GI11, GI19 |
| Heuristic roots: same-file candidates only in Rule 3 | ✓ §9.3 Rule 3 table; GI23 |
| Phase 1 API unchanged | ✓ §1 |
| No global-uniqueness resolution | ✓ No such rule in §9.3 |
| `SymbolId.mod_path` never provisional | ✓ §5.4; Step 6 after Step 5 |
| No `HashMap` in analysis path; all ordered collections use `BTree*` | ✓ Throughout |
| No `UnresolvedCall` contributes to traversable graph edge | ✓ `unresolved_calls` is a separate `Vec`; BFS traverses graph only |

---

## 20. Revised implementation step totals (reconciled)

| Step | Subtotal |
|---|---|
| Step 2a — `parser.rs` | **76** (18 P + 2 P-NL + 14 C + 10 I + 13 Mod + 10 Sh + 9 Al) |
| Step 2b — `git.rs` | **2** (L1–L2) |
| Step 2c — `graph.rs` | **54** (13 G + 10 R + 8 M + 23 GI) |
| Step 2d — `impact.rs` | **20** (IP1–IP20) |
| **Total new tests** | **152** |
| Existing Phase 1 tests | 28 |
| **Grand total** | **180** |

---

## 21. Supported features and limitations

### Supported and validated (by tests listed above)

- Qualified free-function calls with `crate::`, `self::`, `super::`, `LocalMod`,
  single-level `ModuleAlias` anchors
- `use` import resolution with explicit `module_path` / `item_name` separation
- Explicit function aliases (`use … as`): `ImportEntry`; explicit module aliases:
  `ModuleAliasEntry`
- Two-phase classification for ambiguous unaliased imports
- Bare calls in the same module (exact module path match)
- `self.method()` inside inherent impl blocks, one candidate, Conventional-owned file
- Standard Rust file-to-module layout validated via `mod` declarations with correct
  `root_dir + M + name` formula
- Multiple crate roots as separate namespaces (conventional layouts)
- Module-scoped import tables (no parent inheritance)
- Shadowing detection: simple-identifier params/`let`; unsupported forms →
  whole-function fallback
- Shared-file per-crate identities; within-file resolution only
- Unowned-file isolation: `CrateId::unowned()` sentinel; same-file candidates only
- Heuristic-root isolation: same-file candidates only for Rule 3
- `fn_def_index` for complete `SymbolId` uniqueness across all definitions in a file
- Nested local function exclusion from candidate collection
- Two-pass shortest-path BFS with correct propagation, stale-entry handling, and
  four-level tie-breaking
- Deterministic output

### Recorded as `UnresolvedCall` (advisory, never propagated as impact)

Calls inside closures, unsupported bindings, unsupported param patterns, function-body
`use`, glob imports, non-`self` method receivers, `self` in trait impls, chained receivers,
complex callees, bare calls with no match, ambiguous matches, unanchored paths, shared
ownership, cross-crate calls, `super::` beyond root, `#[path]` attributes, both module
file candidates present, module file not found, no crate root discovered, heuristic roots,
duplicate aliases, multi-level alias paths, ambiguous import classification, nested local
function calls.

### Outside Phase 2 scope (require compiler-level analysis)

Trait-object dispatch, function pointers, proc-macro expansion, `Cargo.toml` parsing,
cross-crate resolution, integration/example/bench/build crates, deleted function caller
impact (requires base-commit graph), `for`/`if let`/`while let`/`match` binding
resolution, re-export chains, `#[path]` attributes, full Cargo workspace analysis, type
checking, closure call resolution, intra-function local function resolution.

---

## 22. False-negative and false-positive risks

| Risk | Type | Consequence |
|---|---|---|
| Closures all unresolved | False negative | High rate in async/closure-heavy code |
| Unsupported binding form marks entire function | False negative | Any function with `for`, `match`, etc. loses all bare call resolution |
| Unsupported parameter pattern marks entire function | False negative | Functions with destructured parameters lose all bare call resolution |
| Function-body `use` marks entire function | False negative | Idiomatic local-import patterns lose resolution |
| Nested local functions excluded from candidates | False negative | Calls to `fn` defined inside another `fn` are `NotFound` |
| Destructuring not detected as shadow within unsupported set | Mitigated | Whole-function `UnsupportedBindingForm` fallback prevents most false positives |
| Ambiguous import classification: `use a::b` → `ModuleAliasEntry` | Conservative false negative | Bare call `b()` marked `AmbiguousImportClassification` even when `b` is clearly a function in some contexts |

---

*End of R14 architecture document.*

*File: `D:\Rust\Projects\ChangeLens\docs\phase2-architecture-r14.md`*
*Phase 1 source files: unchanged.*
*Implementation: not started.*
