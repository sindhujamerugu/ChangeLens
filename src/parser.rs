/// parser.rs — Source-code function extraction
///
/// # Responsibility
/// Given the text of a Rust source file, parse it with tree-sitter and
/// return every `fn` defined in it, identified by name and line range.
///
/// # Phase 1 scope
/// Only Rust (`fn` items) is supported.  Known limitations:
/// - **Closures** (`|x| { … }`) are not returned — they produce
///   `closure_expression` nodes in the tree-sitter Rust grammar, not
///   `function_item` nodes.
/// - **Macro-generated functions** (e.g. those emitted by `#[async_trait]`
///   or `#[derive(…)]`) are invisible because tree-sitter operates on source
///   text before macro expansion.
///
/// # Async functions
/// `async fn foo()` is fully supported.  tree-sitter still produces a
/// `function_item` node for async functions; the `async` keyword is simply
/// an extra child node alongside the `fn` keyword.
///
/// # Line numbers
/// All line numbers are 1-based to match git diff output and user
/// expectations.
use anyhow::{Context, Result};
use std::path::Path;
use tree_sitter::Node;

// ---------------------------------------------------------------------------
// Public data types
// ---------------------------------------------------------------------------

/// A function discovered in a source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionSpan {
    /// The function's identifier, e.g. `"parse_file"`.
    pub name: String,
    /// First line of the function definition (1-based, inclusive).
    pub start_line: u32,
    /// Last line of the function definition (1-based, inclusive).
    pub end_line: u32,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Parse a Rust source file on disk and return all function definitions.
///
/// Reads the file content and delegates to `extract_functions`.
///
/// # Errors
/// Returns an error for I/O failures, grammar ABI mismatches, or if the
/// parse is interrupted (should not happen in normal operation).
#[allow(dead_code)] // Public utility; used in tests and future phases.
pub fn parse_file(path: &Path) -> Result<Vec<FunctionSpan>> {
    let source = std::fs::read_to_string(path)
        .with_context(|| format!("Could not read source file: {}", path.display()))?;

    extract_functions(&source).with_context(|| format!("Failed to parse {}", path.display()))
}

/// Parse Rust source code supplied as a string and return all function
/// definitions it contains.
///
/// Returns an empty vec (not an error) when the file contains no functions
/// or when tree-sitter encounters syntax errors — the parser is
/// error-tolerant and recovers as many functions as it can.
///
/// # Errors
/// Returns an error only for grammar ABI mismatch or parse interruption.
/// Neither should occur in a correctly built binary, but returning `Result`
/// here means the caller can propagate the failure rather than aborting.
pub fn extract_functions(source: &str) -> Result<Vec<FunctionSpan>> {
    // --- 1. Build a tree-sitter parser for Rust --------------------------
    let mut parser = tree_sitter::Parser::new();

    // `set_language` can fail when the ABI version of the `tree-sitter`
    // runtime crate doesn't match the version the grammar was compiled
    // against.  This can happen if `cargo update` bumps one crate but not
    // the other.  We surface it as a recoverable error rather than aborting.
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .context("tree-sitter-rust grammar ABI mismatch — try `cargo update`")?;

    // --- 2. Parse the source ---------------------------------------------
    // `parse` returns `None` only if the parser was cancelled via a timeout
    // or progress callback, neither of which we set.  We treat `None` as an
    // unexpected error so the caller sees a clear message rather than a panic.
    let tree = parser
        .parse(source, None)
        .context("tree-sitter parse returned None unexpectedly")?;

    // --- 3. Walk the tree and collect function_item nodes ----------------
    let mut functions = Vec::new();
    walk_node(tree.root_node(), source, &mut functions);
    Ok(functions)
}

// ---------------------------------------------------------------------------
// Private helpers
// ---------------------------------------------------------------------------

/// Recursively walk a tree-sitter `Node`, collecting every `function_item`.
///
/// tree-sitter models a Rust function as:
///
/// ```text
/// (function_item
///   name: (identifier)
///   parameters: (parameters …)
///   body: (block …))
/// ```
///
/// We recurse unconditionally so that methods inside `impl` blocks,
/// nested functions, and `async fn` items are all discovered.
fn walk_node(node: Node, source: &str, out: &mut Vec<FunctionSpan>) {
    if node.kind() == "function_item" {
        if let Some(span) = extract_function_span(node, source) {
            out.push(span);
        }
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_node(child, source, out);
    }
}

/// Extract name and line range from a `function_item` node.
///
/// Returns `None` if the name field is absent (malformed source) rather
/// than panicking.
fn extract_function_span(node: Node, source: &str) -> Option<FunctionSpan> {
    let name_node = node.child_by_field_name("name")?;
    let name = name_node.utf8_text(source.as_bytes()).ok()?.to_string();

    // tree-sitter rows are 0-based; convert to 1-based line numbers.
    let start_line = (node.start_position().row + 1) as u32;
    let end_line = (node.end_position().row + 1) as u32;

    Some(FunctionSpan {
        name,
        start_line,
        end_line,
    })
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // Convenience wrapper so tests can call extract_functions and unwrap
    // without boilerplate.
    fn parse(src: &str) -> Vec<FunctionSpan> {
        extract_functions(src).expect("extract_functions failed unexpectedly")
    }

    #[test]
    fn extracts_two_top_level_functions() {
        let source = r#"
fn foo() {
    println!("foo");
}

fn bar(x: i32) -> i32 {
    x + 1
}
"#;
        let fns = parse(source);
        assert_eq!(fns.len(), 2, "expected 2 functions, got: {fns:?}");
        assert_eq!(fns[0].name, "foo");
        assert_eq!(fns[1].name, "bar");
        assert_eq!(fns[0].start_line, 2);
        assert!(fns[1].start_line > fns[0].end_line);
    }

    #[test]
    fn extracts_functions_inside_impl_block() {
        let source = r#"
struct Counter { value: u32 }

impl Counter {
    fn new() -> Self {
        Counter { value: 0 }
    }

    fn increment(&mut self) {
        self.value += 1;
    }
}
"#;
        let fns = parse(source);
        let names: Vec<&str> = fns.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"new"), "missing 'new': {names:?}");
        assert!(
            names.contains(&"increment"),
            "missing 'increment': {names:?}"
        );
    }

    /// Syntax errors must not cause a panic; partial results are acceptable.
    #[test]
    fn tolerates_syntax_errors() {
        let source = r#"
fn broken( {
    let x = 1;
}

fn valid() {}
"#;
        // Must not panic.
        let result = extract_functions(source);
        assert!(
            result.is_ok(),
            "extract_functions must return Ok even on bad syntax"
        );
    }

    #[test]
    fn empty_source_returns_empty_vec() {
        assert!(parse("").is_empty());
    }

    #[test]
    fn no_functions_returns_empty_vec() {
        let source = r#"
struct Point { x: f64, y: f64 }
enum Color { Red, Green, Blue }
const MAX: u32 = 100;
"#;
        assert!(parse(source).is_empty());
    }

    #[test]
    fn line_numbers_are_one_based() {
        let source = "fn only() {}\n";
        let fns = parse(source);
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].start_line, 1, "start_line should be 1-based");
        assert_eq!(fns[0].end_line, 1);
    }

    /// `async fn` must be detected: tree-sitter still produces a
    /// `function_item` node for async functions.
    #[test]
    fn extracts_async_functions() {
        let source = r#"
use std::future::Future;

async fn fetch_data(url: &str) -> String {
    // body
    url.to_string()
}

struct Handler;

impl Handler {
    async fn handle(&self, input: u32) -> u32 {
        input * 2
    }
}
"#;
        let fns = parse(source);
        let names: Vec<&str> = fns.iter().map(|f| f.name.as_str()).collect();
        assert!(
            names.contains(&"fetch_data"),
            "async fn 'fetch_data' not found: {names:?}"
        );
        assert!(
            names.contains(&"handle"),
            "async method 'handle' not found: {names:?}"
        );
    }

    /// A function whose entire body is replaced must be identified by both
    /// old-side and new-side range overlap.  This test validates the
    /// extract_functions side of that scenario.
    #[test]
    fn function_span_covers_entire_body() {
        let source = "fn process() {\n    let a = 1;\n    let b = 2;\n    a + b\n}\n";
        let fns = parse(source);
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].name, "process");
        assert_eq!(fns[0].start_line, 1);
        assert_eq!(fns[0].end_line, 5);
    }
}

// ===========================================================================
// PHASE 2 — data types (R14 §5–§8)
// ===========================================================================
use std::collections::BTreeMap;

/// Confidence level for a discovered crate root.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CrateConfidence {
    Conventional,
    Heuristic,
}

/// Identity of a Rust crate root within the repository snapshot.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CrateId {
    pub root_file: String,
    pub confidence: CrateConfidence,
}

impl CrateId {
    pub fn unowned() -> Self {
        CrateId {
            root_file: String::new(),
            confidence: CrateConfidence::Heuristic,
        }
    }
    pub fn is_unowned_sentinel(&self) -> bool {
        self.root_file.is_empty()
    }
}

/// Impl block context for a function definition.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImplContext {
    Free,
    Inherent(String),
    TraitImpl {
        trait_repr: String,
        type_repr: String,
    },
}

/// Stable unique identifier for one function definition.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymbolId {
    pub crate_id: CrateId,
    pub file: String,
    pub mod_path: Vec<String>,
    pub impl_context: ImplContext,
    pub fn_name: String,
    /// Per-file source-order index (0-based pre-order). Unique within a file.
    pub fn_def_index: u32,
}

/// A function discovered during Phase 2 full parsing.
#[derive(Debug, Clone)]
pub struct FunctionDef {
    pub id: SymbolId,
    pub start_line: u32,
    pub end_line: u32,
    /// True when this function is defined inside another function's body.
    pub is_local_fn: bool,
    /// Shadow and binding analysis for this function's body.
    pub body_analysis: FunctionBodyAnalysis,
}

/// Per-function body analysis used by graph.rs Rule 0 (shadow checks).
#[derive(Debug, Clone, Default)]
pub struct FunctionBodyAnalysis {
    /// Simple-identifier parameter and let-binding names found in this body.
    pub shadow_names: std::collections::BTreeSet<String>,
    /// True if any unsupported binding form (for/if-let/while-let/match/destructuring)
    /// was found anywhere in the body (excluding closure bodies).
    pub has_unsupported_bindings: bool,
    /// True if any parameter uses a non-simple-identifier pattern.
    pub has_unsupported_params: bool,
    /// True if any `use` declaration was found inside the function body.
    pub has_function_body_use: bool,
}

/// Identifies one import scope within a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopeId(pub u32);

/// One module's import scope.
#[derive(Debug, Clone)]
pub struct Scope {
    pub module_mod_path: Vec<String>,
    pub imports: Vec<ImportEntry>,
    pub module_aliases: Vec<ModuleAliasEntry>,
}

/// One entry in a module's import table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportEntry {
    pub local_name: String,
    pub module_path: Vec<String>,
    pub item_name: String,
    pub unresolvable_reason: Option<ImportUnresolvableReason>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportUnresolvableReason {
    GlobImport,
    SuperBeyondCrateRoot,
    UnknownPathAnchor,
    AmbiguousImportClassification,
}

/// A module alias: `use crate::services as svc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleAliasEntry {
    pub local_alias: String,
    pub canonical_mod_path: Vec<String>,
    pub scope_id: ScopeId,
}

/// R15 per-call-site lexical binding snapshot computed at the moment a
/// `call_expression` is visited in source evaluation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CallSiteBindingState {
    /// True if an unsupported binding construct is lexically active at this call site.
    pub in_unsupported_binding_scope: bool,
    /// True if an active parameter or in-scope `let`/`for` simple-identifier binding
    /// matches the shadow lookup target for this call's `PathAnchor`.
    pub shadowed_by_local: bool,
}

/// An un-resolved call expression extracted from a function body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawCallSite {
    pub callee_name: String,
    pub path_prefix: Vec<String>,
    pub path_anchor: PathAnchor,
    pub call_kind: CallKind,
    pub receiver_is_self: bool,
    pub scope_id: ScopeId,
    pub inside_closure: bool,
    pub binding_state: CallSiteBindingState,
    pub start_line: u32,
    pub start_col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathAnchor {
    None,
    Crate,
    SelfMod,
    Super(u8),
    LocalMod,
    ModuleAlias,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallKind {
    Free,
    Method,
    Complex,
}

/// An out-of-line `mod name;` declaration.
#[derive(Debug, Clone)]
pub struct ModDeclaration {
    pub declaring_file: String,
    pub declared_name: String,
    pub candidate_paths: [String; 2],
    pub declared_mod_path: Vec<String>,
    pub has_path_attribute: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleResolutionStatus {
    Resolved(String),
    FileNotFound,
    AmbiguousModuleFile,
    UnsupportedPathAttribute,
}

/// Complete output of `parse_file_full` for a single source file.
pub struct ParsedFile {
    pub function_defs: Vec<FunctionDef>,
    pub raw_call_sites: Vec<RawCallSite>,
    pub mod_declarations: Vec<ModDeclaration>,
    pub scopes: BTreeMap<ScopeId, Scope>,
    pub root_scope_id: ScopeId,
}

// ===========================================================================
// PHASE 2 — normalize_type_repr
// ===========================================================================

/// Normalize an impl type repr: collapse whitespace, remove spaces near <>,
/// strip lifetime parameters.
pub fn normalize_type_repr(raw: &str) -> String {
    let s = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s
        .replace("< ", "<")
        .replace(" >", ">")
        .replace(" ,", ",")
        .replace(", ", ",")
        .replace("& ", "&");
    strip_lifetimes(&s)
}

fn strip_lifetimes(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\'' {
            // consume lifetime identifier
            i += 1;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            if out.ends_with('&') {
                // Normalize `&'a Foo` -> `&Foo` and `&'a mut Foo` -> `&mut Foo`.
                while i < chars.len() && chars[i].is_whitespace() {
                    i += 1;
                }
            } else if i < chars.len() && chars[i] == ',' {
                // Skip the following comma separator (and any space after it).
                // Keep any preceding comma intact so `Foo<T,'a,U>` becomes `Foo<T,U>`.
                i += 1;
                while i < chars.len() && chars[i].is_whitespace() {
                    i += 1;
                }
            } else if out.ends_with(", ") {
                // Trailing lifetime: remove the preceding ", ".
                out.truncate(out.len() - 2);
            } else if out.ends_with(',') {
                // Trailing lifetime: remove the preceding ",".
                out.pop();
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    let out = out.replace("<>", "");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ===========================================================================
// PHASE 2 — parse_file_full
// ===========================================================================

/// Full Phase 2 parse of a source file.
pub fn parse_file_full(
    source: &str,
    file_path: &str,
    crate_id: CrateId,
    logical_mod_path: Vec<String>,
    root_dir: &str,
) -> anyhow::Result<ParsedFile> {
    let mut ts_parser = tree_sitter::Parser::new();
    ts_parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .context("tree-sitter-rust grammar ABI mismatch")?;
    let tree = ts_parser
        .parse(source, None)
        .context("tree-sitter parse returned None")?;

    let source_bytes = source.as_bytes().to_vec();
    let mut ctx = P2Ctx {
        source_bytes,
        file_path: file_path.to_string(),
        crate_id: crate_id.clone(),
        root_dir: normalize_root_dir(root_dir),
        fn_counter: 0,
        scope_counter: 0,
        scopes: BTreeMap::new(),
    };

    let root_scope = ctx.new_scope(logical_mod_path.clone());
    let mut defs: Vec<FunctionDef> = Vec::new();
    let mut calls: Vec<RawCallSite> = Vec::new();
    let mut mods: Vec<ModDeclaration> = Vec::new();

    p2_walk(
        tree.root_node(),
        &mut ctx,
        root_scope,
        &logical_mod_path,
        false,
        false,
        &mut defs,
        &mut calls,
        &mut mods,
    );

    Ok(ParsedFile {
        function_defs: defs,
        raw_call_sites: calls,
        mod_declarations: mods,
        scopes: ctx.scopes,
        root_scope_id: root_scope,
    })
}

struct P2Ctx {
    source_bytes: Vec<u8>,
    file_path: String,
    crate_id: CrateId,
    root_dir: String,
    fn_counter: u32,
    scope_counter: u32,
    scopes: BTreeMap<ScopeId, Scope>,
}

impl P2Ctx {
    fn text(&self, node: Node) -> &str {
        node.utf8_text(&self.source_bytes).unwrap_or("")
    }
    fn new_scope(&mut self, path: Vec<String>) -> ScopeId {
        let id = ScopeId(self.scope_counter);
        self.scope_counter += 1;
        self.scopes.insert(
            id,
            Scope {
                module_mod_path: path,
                imports: Vec::new(),
                module_aliases: Vec::new(),
            },
        );
        id
    }
    fn next_fn_idx(&mut self) -> u32 {
        let v = self.fn_counter;
        self.fn_counter += 1;
        v
    }
}

/// Normalize a crate root directory so `"src"` and `"src/"` behave identically.
fn normalize_root_dir(root_dir: &str) -> String {
    let trimmed = root_dir.trim_end_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}/")
    }
}

/// R15 lexical frame for scope-accurate binding and shadow tracking.
#[derive(Default)]
struct LexicalFrame {
    shadow_names: std::collections::BTreeSet<String>,
    has_unsupported_binding: bool,
}

/// Stack of active lexical frames inside a single `function_item`.
struct LexicalBindingEnv {
    frames: Vec<LexicalFrame>,
}

impl LexicalBindingEnv {
    fn with_params(fn_node: Node, ctx: &P2Ctx) -> Self {
        let mut root = LexicalFrame::default();
        let mut ignored_unsupported_params = false;
        if let Some(params) = fn_node.child_by_field_name("parameters") {
            let mut cur = params.walk();
            for param in params.children(&mut cur) {
                if param.kind() == "parameter"
                    && let Some(p) = param.child_by_field_name("pattern")
                {
                    analyse_pattern(
                        p,
                        ctx,
                        &mut root.shadow_names,
                        &mut ignored_unsupported_params,
                        true,
                    );
                }
            }
        }
        LexicalBindingEnv { frames: vec![root] }
    }

    fn push_frame(&mut self) {
        self.frames.push(LexicalFrame::default());
    }

    fn push_tainted_frame(&mut self) {
        self.frames.push(LexicalFrame {
            shadow_names: std::collections::BTreeSet::new(),
            has_unsupported_binding: true,
        });
    }

    fn pop_frame(&mut self) {
        if self.frames.len() > 1 {
            self.frames.pop();
        }
    }

    fn apply_pattern(&mut self, pattern: Node, ctx: &P2Ctx) {
        if let Some(frame) = self.frames.last_mut() {
            analyse_pattern(
                pattern,
                ctx,
                &mut frame.shadow_names,
                &mut frame.has_unsupported_binding,
                true,
            );
        }
    }

    fn in_unsupported_scope(&self) -> bool {
        self.frames.iter().any(|f| f.has_unsupported_binding)
    }

    fn is_name_shadowed(&self, name: &str) -> bool {
        self.frames.iter().any(|f| f.shadow_names.contains(name))
    }

    fn snapshot(
        &self,
        anchor: &PathAnchor,
        callee_name: &str,
        path_prefix: &[String],
    ) -> CallSiteBindingState {
        let shadowed_by_local = match anchor {
            PathAnchor::None => self.is_name_shadowed(callee_name),
            // Explicitly anchored paths cannot be shadowed by local value bindings.
            PathAnchor::Crate | PathAnchor::SelfMod | PathAnchor::Super(_) => false,
            PathAnchor::LocalMod | PathAnchor::ModuleAlias | PathAnchor::Unknown => path_prefix
                .first()
                .is_some_and(|first| self.is_name_shadowed(first)),
        };

        CallSiteBindingState {
            in_unsupported_binding_scope: self.in_unsupported_scope(),
            shadowed_by_local,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn p2_walk(
    node: Node,
    ctx: &mut P2Ctx,
    scope: ScopeId,
    mod_path: &[String],
    in_fn: bool,
    in_closure: bool,
    defs: &mut Vec<FunctionDef>,
    calls: &mut Vec<RawCallSite>,
    mods: &mut Vec<ModDeclaration>,
) {
    let mut no_env: Option<LexicalBindingEnv> = None;
    p2_walk_inner(
        node,
        ctx,
        scope,
        mod_path,
        in_fn,
        in_closure,
        &mut no_env,
        defs,
        calls,
        mods,
    );
}

#[allow(clippy::too_many_arguments)]
fn p2_walk_inner(
    node: Node,
    ctx: &mut P2Ctx,
    scope: ScopeId,
    mod_path: &[String],
    in_fn: bool,
    in_closure: bool,
    env: &mut Option<LexicalBindingEnv>,
    defs: &mut Vec<FunctionDef>,
    calls: &mut Vec<RawCallSite>,
    mods: &mut Vec<ModDeclaration>,
) {
    match node.kind() {
        "mod_item" => {
            let name = node
                .child_by_field_name("name")
                .map(|n| ctx.text(n).to_string())
                .unwrap_or_default();
            let has_body = node.child_by_field_name("body").is_some();
            let has_path_attr = p2_has_path_attr(node, ctx);

            if has_body && !name.is_empty() {
                let mut child_path = mod_path.to_vec();
                child_path.push(name);
                let child_scope = ctx.new_scope(child_path.clone());
                let body = node.child_by_field_name("body").unwrap();
                let mut cur = body.walk();
                for child in body.children(&mut cur) {
                    p2_walk_inner(
                        child,
                        ctx,
                        child_scope,
                        &child_path,
                        in_fn,
                        in_closure,
                        env,
                        defs,
                        calls,
                        mods,
                    );
                }
            } else if !name.is_empty() {
                let mut decl_path = mod_path.to_vec();
                decl_path.push(name.clone());
                let prefix = if mod_path.is_empty() {
                    ctx.root_dir.clone()
                } else {
                    format!("{}{}/", ctx.root_dir, mod_path.join("/"))
                };
                mods.push(ModDeclaration {
                    declaring_file: ctx.file_path.clone(),
                    declared_name: name.clone(),
                    candidate_paths: [
                        format!("{}{}.rs", prefix, name),
                        format!("{}{}/mod.rs", prefix, name),
                    ],
                    declared_mod_path: decl_path,
                    has_path_attribute: has_path_attr,
                });
            }
            return;
        }
        "function_item" => {
            let idx = ctx.next_fn_idx();
            let fn_name = node
                .child_by_field_name("name")
                .map(|n| ctx.text(n).to_string())
                .unwrap_or_default();
            let impl_ctx = p2_impl_context(node, ctx);
            let start_line = (node.start_position().row + 1) as u32;
            let end_line = (node.end_position().row + 1) as u32;

            // Keep R14 FunctionBodyAnalysis summary intact for existing tests/flags.
            let body_analysis = analyse_function_body(node, ctx);

            defs.push(FunctionDef {
                id: SymbolId {
                    crate_id: ctx.crate_id.clone(),
                    file: ctx.file_path.clone(),
                    mod_path: mod_path.to_vec(),
                    impl_context: impl_ctx,
                    fn_name,
                    fn_def_index: idx,
                },
                start_line,
                end_line,
                is_local_fn: in_fn,
                body_analysis,
            });

            // Every function_item (top-level or nested) gets an isolated lexical env.
            if let Some(body) = node.child_by_field_name("body") {
                let mut fn_env = Some(LexicalBindingEnv::with_params(node, ctx));
                p2_walk_inner(
                    body,
                    ctx,
                    scope,
                    mod_path,
                    true,
                    in_closure,
                    &mut fn_env,
                    defs,
                    calls,
                    mods,
                );
            }
            return;
        }
        "closure_expression" => {
            // Preserve InsideClosure semantics and isolate any closure bindings.
            if let Some(e) = env.as_mut() {
                e.push_frame();
            }
            if let Some(body) = node.child_by_field_name("body") {
                p2_walk_inner(
                    body, ctx, scope, mod_path, in_fn, true, env, defs, calls, mods,
                );
            }
            if let Some(e) = env.as_mut() {
                e.pop_frame();
            }
            return;
        }
        "block" if env.is_some() => {
            if let Some(e) = env.as_mut() {
                e.push_frame();
            }
            let mut cur = node.walk();
            for child in node.children(&mut cur) {
                p2_walk_inner(
                    child, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            if let Some(e) = env.as_mut() {
                e.pop_frame();
            }
            return;
        }
        "let_declaration" if env.is_some() => {
            // 1. Evaluate initializer in current scope BEFORE pattern binds.
            if let Some(val) = node.child_by_field_name("value") {
                p2_walk_inner(
                    val, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            // 2. For `let ... else { alt }`, alt runs in an isolated child frame
            //    and cannot observe `pattern`.
            if let Some(alt) = node.child_by_field_name("alternative") {
                if let Some(e) = env.as_mut() {
                    e.push_frame();
                }
                p2_walk_inner(
                    alt, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
                if let Some(e) = env.as_mut() {
                    e.pop_frame();
                }
            }
            // 3. Apply pattern to current frame for subsequent statements only.
            //    Simple idents shadow normally without tainting the block.
            if let Some(pat) = node.child_by_field_name("pattern")
                && let Some(e) = env.as_mut()
            {
                e.apply_pattern(pat, ctx);
            }
            return;
        }
        "for_expression" if env.is_some() => {
            // 1. Evaluate iterator expression in outer scope.
            if let Some(val) = node.child_by_field_name("value") {
                p2_walk_inner(
                    val, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            // 2. Push child frame for loop body; simple ident shadows without tainting.
            if let Some(e) = env.as_mut() {
                e.push_frame();
            }
            if let Some(pat) = node.child_by_field_name("pattern")
                && let Some(e) = env.as_mut()
            {
                e.apply_pattern(pat, ctx);
            }
            if let Some(body) = node.child_by_field_name("body") {
                p2_walk_inner(
                    body, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            if let Some(e) = env.as_mut() {
                e.pop_frame();
            }
            return;
        }
        "match_expression" if env.is_some() => {
            // 1. Evaluate scrutinee in outer scope.
            if let Some(val) = node.child_by_field_name("value") {
                p2_walk_inner(
                    val, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            // 2. Each match_arm guard (match_pattern.condition) and body run in
            //    a conservatively tainted child frame.
            if let Some(match_block) = node.child_by_field_name("body") {
                let mut cur = match_block.walk();
                for arm in match_block.children(&mut cur) {
                    if arm.kind() != "match_arm" {
                        continue;
                    }
                    if let Some(e) = env.as_mut() {
                        e.push_tainted_frame();
                    }
                    if let Some(match_pat) = arm.child_by_field_name("pattern")
                        && let Some(guard) = match_pat.child_by_field_name("condition")
                    {
                        p2_walk_inner(
                            guard, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                        );
                    }
                    if let Some(arm_val) = arm.child_by_field_name("value") {
                        p2_walk_inner(
                            arm_val, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls,
                            mods,
                        );
                    }
                    if let Some(e) = env.as_mut() {
                        e.pop_frame();
                    }
                }
            }
            return;
        }
        "if_expression" if env.is_some() => {
            let mut pushed_taint = false;
            if let Some(cond) = node.child_by_field_name("condition") {
                pushed_taint = walk_branch_condition(
                    cond, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            if let Some(conseq) = node.child_by_field_name("consequence") {
                p2_walk_inner(
                    conseq, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            if pushed_taint && let Some(e) = env.as_mut() {
                e.pop_frame();
            }
            // `else_clause` does not see `let_condition` / `let_chain` bindings.
            if let Some(alt) = node.child_by_field_name("alternative") {
                let mut cur = alt.walk();
                for child in alt.named_children(&mut cur) {
                    p2_walk_inner(
                        child, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                    );
                }
            }
            return;
        }
        "while_expression" if env.is_some() => {
            let mut pushed_taint = false;
            if let Some(cond) = node.child_by_field_name("condition") {
                pushed_taint = walk_branch_condition(
                    cond, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            if let Some(body) = node.child_by_field_name("body") {
                p2_walk_inner(
                    body, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            if pushed_taint && let Some(e) = env.as_mut() {
                e.pop_frame();
            }
            return;
        }
        "use_declaration" if !in_fn => {
            if let Some(arg) = node.child_by_field_name("argument") {
                let mut entries: Vec<ImportEntry> = Vec::new();
                let initial = UsePathState::empty();
                p2_collect_use(arg, ctx, &initial, mod_path, scope, &mut entries);
                if let Some(s) = ctx.scopes.get_mut(&scope) {
                    s.imports.extend(entries);
                }
            }
            return;
        }
        "call_expression" => {
            if let Some(cs) = p2_call_site(node, ctx, scope, in_closure, env.as_ref()) {
                calls.push(cs);
            }
            // fall through to recurse for nested calls
        }
        _ => {}
    }
    let mut cur = node.walk();
    for child in node.children(&mut cur) {
        p2_walk_inner(
            child, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
        );
    }
}

/// Walk an `if_expression` / `while_expression` condition explicitly.
/// Returns `true` if a tainted child frame was pushed for the branch/loop body.
#[allow(clippy::too_many_arguments)]
fn walk_branch_condition(
    cond: Node,
    ctx: &mut P2Ctx,
    scope: ScopeId,
    mod_path: &[String],
    in_fn: bool,
    in_closure: bool,
    env: &mut Option<LexicalBindingEnv>,
    defs: &mut Vec<FunctionDef>,
    calls: &mut Vec<RawCallSite>,
    mods: &mut Vec<ModDeclaration>,
) -> bool {
    match cond.kind() {
        "let_condition" => {
            if let Some(val) = cond.child_by_field_name("value") {
                p2_walk_inner(
                    val, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                );
            }
            if let Some(e) = env.as_mut() {
                e.push_tainted_frame();
            }
            true
        }
        "let_chain" => {
            let mut pushed_taint = false;
            let mut cur = cond.walk();
            for op in cond.named_children(&mut cur) {
                if op.kind() == "let_condition" {
                    if let Some(val) = op.child_by_field_name("value") {
                        p2_walk_inner(
                            val, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                        );
                    }
                    if !pushed_taint {
                        if let Some(e) = env.as_mut() {
                            e.push_tainted_frame();
                        }
                        pushed_taint = true;
                    }
                } else {
                    p2_walk_inner(
                        op, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
                    );
                }
            }
            pushed_taint
        }
        _ => {
            p2_walk_inner(
                cond, ctx, scope, mod_path, in_fn, in_closure, env, defs, calls, mods,
            );
            false
        }
    }
}

fn is_path_attribute(attr_item: Node, ctx: &P2Ctx) -> bool {
    if attr_item.kind() != "attribute_item" {
        return false;
    }
    let mut cur = attr_item.walk();
    for child in attr_item.named_children(&mut cur) {
        if child.kind() == "attribute"
            && let Some(name_node) = child.named_child(0)
        {
            return name_node.kind() == "identifier"
                && ctx.text(name_node) == "path"
                && child.child_by_field_name("value").is_some();
        }
    }
    false
}

fn p2_has_path_attr(node: Node, ctx: &P2Ctx) -> bool {
    // Check children of the mod_item itself
    let mut cur = node.walk();
    for child in node.children(&mut cur) {
        if is_path_attribute(child, ctx) {
            return true;
        }
    }
    // Also check previous siblings (outer attributes appear before the mod_item)
    let mut prev = node.prev_sibling();
    while let Some(sib) = prev {
        if is_path_attribute(sib, ctx) {
            return true;
        }
        // Stop at non-attribute siblings
        if sib.kind() != "attribute_item"
            && sib.kind() != "line_comment"
            && sib.kind() != "block_comment"
        {
            break;
        }
        prev = sib.prev_sibling();
    }
    false
}

fn p2_impl_context(fn_node: Node, ctx: &P2Ctx) -> ImplContext {
    let mut cur = fn_node.parent();
    while let Some(p) = cur {
        match p.kind() {
            "declaration_list" | "block" => {
                cur = p.parent();
            }
            "impl_item" => {
                let type_repr = p
                    .child_by_field_name("type")
                    .map(|n| normalize_type_repr(ctx.text(n)))
                    .unwrap_or_default();
                return if p.child_by_field_name("trait").is_some() {
                    let trait_repr = p
                        .child_by_field_name("trait")
                        .map(|n| normalize_type_repr(ctx.text(n)))
                        .unwrap_or_default();
                    ImplContext::TraitImpl {
                        trait_repr,
                        type_repr,
                    }
                } else {
                    ImplContext::Inherent(type_repr)
                };
            }
            "function_item" => return ImplContext::Free,
            _ => {
                cur = p.parent();
            }
        }
    }
    ImplContext::Free
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum UsePathAnchor {
    None,
    Crate,
    SelfMod,
    Super,
    External,
    SuperBeyondRoot,
}

#[derive(Debug, Clone)]
struct UsePathState {
    anchor: UsePathAnchor,
    segments: Vec<String>,
}

impl UsePathState {
    fn empty() -> Self {
        UsePathState {
            anchor: UsePathAnchor::None,
            segments: Vec::new(),
        }
    }

    fn unresolvable_reason(&self) -> Option<ImportUnresolvableReason> {
        match self.anchor {
            UsePathAnchor::Crate | UsePathAnchor::SelfMod | UsePathAnchor::Super => None,
            UsePathAnchor::SuperBeyondRoot => Some(ImportUnresolvableReason::SuperBeyondCrateRoot),
            UsePathAnchor::External | UsePathAnchor::None => {
                Some(ImportUnresolvableReason::UnknownPathAnchor)
            }
        }
    }
}

fn p2_collect_use(
    node: Node,
    ctx: &P2Ctx,
    prefix: &UsePathState,
    mod_path: &[String],
    scope_id: ScopeId,
    out: &mut Vec<ImportEntry>,
) {
    match node.kind() {
        "scoped_use_list" => {
            let mut new_prefix = prefix.clone();
            if let Some(p) = node.child_by_field_name("path") {
                p2_extend_path(p, ctx, mod_path, &mut new_prefix);
            }
            if let Some(list) = node.child_by_field_name("list") {
                let mut cur = list.walk();
                for child in list.children(&mut cur) {
                    if !matches!(child.kind(), "{" | "}" | ",") {
                        p2_collect_use(child, ctx, &new_prefix, mod_path, scope_id, out);
                    }
                }
            }
        }
        "use_list" => {
            let mut cur = node.walk();
            for child in node.children(&mut cur) {
                if !matches!(child.kind(), "{" | "}" | ",") {
                    p2_collect_use(child, ctx, prefix, mod_path, scope_id, out);
                }
            }
        }
        "use_as_clause" => {
            let local = node
                .child_by_field_name("alias")
                .map(|n| ctx.text(n).to_string())
                .unwrap_or_default();
            if let Some(path) = node.child_by_field_name("path") {
                let mut state = prefix.clone();
                p2_extend_path(path, ctx, mod_path, &mut state);
                let reason = state.unresolvable_reason();
                if let Some(item) = state.segments.pop() {
                    out.push(ImportEntry {
                        local_name: local,
                        module_path: if state.anchor == UsePathAnchor::SuperBeyondRoot {
                            Vec::new()
                        } else {
                            state.segments
                        },
                        item_name: item,
                        unresolvable_reason: reason,
                    });
                }
            }
        }
        "use_wildcard" => {
            let mut state = prefix.clone();
            if let Some(child) = node.named_child(0) {
                p2_extend_path(child, ctx, mod_path, &mut state);
            }
            out.push(ImportEntry {
                local_name: "*".to_string(),
                module_path: if state.anchor == UsePathAnchor::SuperBeyondRoot {
                    Vec::new()
                } else {
                    state.segments
                },
                item_name: "*".to_string(),
                unresolvable_reason: Some(ImportUnresolvableReason::GlobImport),
            });
        }
        _ => {
            let mut state = prefix.clone();
            p2_extend_path(node, ctx, mod_path, &mut state);
            let reason = state.unresolvable_reason();
            if let Some(item) = state.segments.pop() {
                out.push(ImportEntry {
                    local_name: item.clone(),
                    module_path: if state.anchor == UsePathAnchor::SuperBeyondRoot {
                        Vec::new()
                    } else {
                        state.segments
                    },
                    item_name: item,
                    unresolvable_reason: reason,
                });
            }
        }
    }
    let _ = scope_id;
}

fn p2_extend_path(node: Node, ctx: &P2Ctx, mod_path: &[String], state: &mut UsePathState) {
    match node.kind() {
        "scoped_identifier" => {
            if let Some(p) = node.child_by_field_name("path") {
                p2_extend_path(p, ctx, mod_path, state);
            }
            if let Some(n) = node.child_by_field_name("name") {
                p2_extend_path(n, ctx, mod_path, state);
            }
        }
        "identifier" => {
            let s = ctx.text(node).to_string();
            if !s.is_empty() {
                if state.anchor == UsePathAnchor::None {
                    state.anchor = UsePathAnchor::External;
                }
                state.segments.push(s);
            }
        }
        "crate" => {
            if state.anchor == UsePathAnchor::None {
                state.anchor = UsePathAnchor::Crate;
            }
        }
        "self" => {
            // At the start of a path (`use self::foo;`), anchor to `mod_path`.
            // Inside a nested use tree (`use crate::a::{self, foo};`), `self`
            // refers to the current prefix itself — do not append `mod_path`.
            if state.anchor == UsePathAnchor::None {
                state.anchor = UsePathAnchor::SelfMod;
                state.segments.extend(mod_path.iter().cloned());
            }
        }
        "super" => {
            match state.anchor {
                UsePathAnchor::None => {
                    state.anchor = UsePathAnchor::Super;
                    state.segments.extend(mod_path.iter().cloned());
                    if state.segments.pop().is_none() {
                        state.anchor = UsePathAnchor::SuperBeyondRoot;
                    }
                }
                UsePathAnchor::Super => {
                    if state.segments.pop().is_none() {
                        state.anchor = UsePathAnchor::SuperBeyondRoot;
                    }
                }
                UsePathAnchor::SuperBeyondRoot => {
                    // Already past crate root — keep unresolvable and never re-seed.
                }
                _ => {
                    if state.segments.pop().is_none() {
                        state.anchor = UsePathAnchor::SuperBeyondRoot;
                    }
                }
            }
        }
        _ => {}
    }
}

fn p2_call_site(
    node: Node,
    ctx: &P2Ctx,
    scope: ScopeId,
    in_closure: bool,
    env: Option<&LexicalBindingEnv>,
) -> Option<RawCallSite> {
    let func = node.child_by_field_name("function")?;
    let sl = (node.start_position().row + 1) as u32;
    let sc = (node.start_position().column + 1) as u32;
    let el = (node.end_position().row + 1) as u32;
    let ec = (node.end_position().column + 1) as u32;

    match func.kind() {
        "identifier" => {
            let name = ctx.text(func).to_string();
            if name.is_empty() {
                return None;
            }
            let binding_state = env
                .map(|e| e.snapshot(&PathAnchor::None, &name, &[]))
                .unwrap_or_default();
            Some(RawCallSite {
                callee_name: name,
                path_prefix: vec![],
                path_anchor: PathAnchor::None,
                call_kind: CallKind::Free,
                receiver_is_self: false,
                scope_id: scope,
                inside_closure: in_closure,
                binding_state,
                start_line: sl,
                start_col: sc,
                end_line: el,
                end_col: ec,
            })
        }
        "scoped_identifier" => {
            let name_node = func.child_by_field_name("name")?;
            let callee = ctx.text(name_node).to_string();
            if callee.is_empty() {
                return None;
            }
            let (prefix, anchor) = p2_scoped_prefix(func, ctx);
            let binding_state = env
                .map(|e| e.snapshot(&anchor, &callee, &prefix))
                .unwrap_or_default();
            Some(RawCallSite {
                callee_name: callee,
                path_prefix: prefix,
                path_anchor: anchor,
                call_kind: CallKind::Free,
                receiver_is_self: false,
                scope_id: scope,
                inside_closure: in_closure,
                binding_state,
                start_line: sl,
                start_col: sc,
                end_line: el,
                end_col: ec,
            })
        }
        "field_expression" => {
            let field = func.child_by_field_name("field")?;
            let callee = ctx.text(field).to_string();
            let value = func.child_by_field_name("value")?;
            let is_self = value.kind() == "self";
            let binding_state = env
                .map(|e| CallSiteBindingState {
                    in_unsupported_binding_scope: e.in_unsupported_scope(),
                    shadowed_by_local: false,
                })
                .unwrap_or_default();
            Some(RawCallSite {
                callee_name: callee,
                path_prefix: vec![],
                path_anchor: PathAnchor::None,
                call_kind: CallKind::Method,
                receiver_is_self: is_self,
                scope_id: scope,
                inside_closure: in_closure,
                binding_state,
                start_line: sl,
                start_col: sc,
                end_line: el,
                end_col: ec,
            })
        }
        _ => Some(RawCallSite {
            callee_name: String::new(),
            path_prefix: vec![],
            path_anchor: PathAnchor::None,
            call_kind: CallKind::Complex,
            receiver_is_self: false,
            scope_id: scope,
            inside_closure: in_closure,
            binding_state: CallSiteBindingState::default(),
            start_line: sl,
            start_col: sc,
            end_line: el,
            end_col: ec,
        }),
    }
}

fn p2_scoped_prefix(node: Node, ctx: &P2Ctx) -> (Vec<String>, PathAnchor) {
    let mut segs: Vec<String> = Vec::new();
    let mut anchor = PathAnchor::Unknown;
    p2_collect_segs(node, ctx, &mut segs, &mut anchor);
    if !segs.is_empty() {
        segs.pop();
    } // callee already captured
    (segs, anchor)
}

fn p2_collect_segs(node: Node, ctx: &P2Ctx, segs: &mut Vec<String>, anchor: &mut PathAnchor) {
    match node.kind() {
        "scoped_identifier" => {
            if let Some(p) = node.child_by_field_name("path") {
                p2_collect_segs(p, ctx, segs, anchor);
            }
            if let Some(n) = node.child_by_field_name("name") {
                p2_collect_segs(n, ctx, segs, anchor);
            }
        }
        "generic_type" => {
            if let Some(t) = node.child_by_field_name("type") {
                p2_collect_segs(t, ctx, segs, anchor);
            }
        }
        "scoped_type_identifier" => {
            if let Some(p) = node.child_by_field_name("path") {
                p2_collect_segs(p, ctx, segs, anchor);
            }
            if let Some(n) = node.child_by_field_name("name") {
                p2_collect_segs(n, ctx, segs, anchor);
            }
        }
        "identifier" | "type_identifier" => segs.push(ctx.text(node).to_string()),
        "crate" => *anchor = PathAnchor::Crate,
        "self" => *anchor = PathAnchor::SelfMod,
        "super" => {
            *anchor = match anchor {
                PathAnchor::Super(n) => PathAnchor::Super(n.saturating_add(1)),
                _ => PathAnchor::Super(1),
            };
        }
        _ => {}
    }
}

// ===========================================================================
// analyse_function_body — populate FunctionBodyAnalysis
// ===========================================================================

fn inner_mut_pattern(mut_node: Node) -> Option<Node> {
    let mut cur = mut_node.walk();
    mut_node
        .named_children(&mut cur)
        .find(|c| c.kind() != "mutable_specifier")
}

fn analyse_pattern(
    pattern: Node,
    ctx: &P2Ctx,
    shadow_names: &mut std::collections::BTreeSet<String>,
    unsupported_flag: &mut bool,
    allow_wildcard: bool,
) {
    match pattern.kind() {
        "identifier" => {
            let s = ctx.text(pattern).to_string();
            if !s.is_empty() {
                shadow_names.insert(s);
            }
        }
        "_" if allow_wildcard => {}
        "mut_pattern" => {
            if let Some(inner) = inner_mut_pattern(pattern) {
                analyse_pattern(inner, ctx, shadow_names, unsupported_flag, allow_wildcard);
            } else {
                *unsupported_flag = true;
            }
        }
        "ref_pattern" => {
            if let Some(inner) = pattern.named_child(0) {
                analyse_pattern(inner, ctx, shadow_names, unsupported_flag, allow_wildcard);
            } else {
                *unsupported_flag = true;
            }
        }
        _ => {
            *unsupported_flag = true;
        }
    }
}

fn analyse_function_body(fn_node: Node, ctx: &P2Ctx) -> FunctionBodyAnalysis {
    let mut a = FunctionBodyAnalysis::default();
    // Parameters
    if let Some(params) = fn_node.child_by_field_name("parameters") {
        let mut cur = params.walk();
        for param in params.children(&mut cur) {
            if param.kind() == "parameter"
                && let Some(p) = param.child_by_field_name("pattern")
            {
                analyse_pattern(
                    p,
                    ctx,
                    &mut a.shadow_names,
                    &mut a.has_unsupported_params,
                    true,
                );
            }
        }
    }
    // Body
    if let Some(body) = fn_node.child_by_field_name("body") {
        walk_body_for_analysis(body, ctx, &mut a);
    }
    a
}

fn walk_body_for_analysis(node: Node, ctx: &P2Ctx, a: &mut FunctionBodyAnalysis) {
    match node.kind() {
        "closure_expression" | "function_item" => return, // separate scope
        "let_declaration" => {
            if node.child_by_field_name("alternative").is_some() {
                // `let ... else { ... };`
                a.has_unsupported_bindings = true;
            }
            if let Some(p) = node.child_by_field_name("pattern") {
                analyse_pattern(
                    p,
                    ctx,
                    &mut a.shadow_names,
                    &mut a.has_unsupported_bindings,
                    true,
                );
            }
        }
        "for_expression" | "match_expression" | "let_condition" | "let_chain" => {
            a.has_unsupported_bindings = true;
        }
        "use_declaration" => {
            a.has_function_body_use = true;
            return;
        }
        _ => {}
    }
    let mut cur = node.walk();
    for child in node.children(&mut cur) {
        walk_body_for_analysis(child, ctx, a);
    }
}

// ===========================================================================
// PHASE 2 tests
// ===========================================================================
#[cfg(test)]
mod phase2_tests {
    use super::*;

    fn pf(src: &str) -> ParsedFile {
        parse_file_full(
            src,
            "src/lib.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec![],
            "src/",
        )
        .unwrap()
    }

    // --- P1–P16 + P4b + P11b ------------------------------------------------

    #[test]
    fn p1_free_fn_free_context() {
        let p = pf("fn foo() {}");
        assert_eq!(p.function_defs[0].id.impl_context, ImplContext::Free);
    }

    #[test]
    fn p2_inherent_impl_method() {
        let p = pf("struct Foo; impl Foo { fn bar() {} }");
        let d = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "bar")
            .unwrap();
        assert_eq!(d.id.impl_context, ImplContext::Inherent("Foo".into()));
    }

    #[test]
    fn p3_trait_impl_method() {
        let src = "use std::fmt; struct Foo; impl fmt::Display for Foo { fn fmt(&self,f:&mut fmt::Formatter)->fmt::Result{write!(f,\"\")} }";
        let p = pf(src);
        let d = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "fmt")
            .unwrap();
        assert!(matches!(d.id.impl_context, ImplContext::TraitImpl { .. }));
    }

    #[test]
    fn p4_two_trait_impls_distinct() {
        let src = "use std::fmt; struct Foo; impl fmt::Display for Foo { fn fmt(&self,f:&mut fmt::Formatter)->fmt::Result{write!(f,\"\")} } impl fmt::Debug for Foo { fn fmt(&self,f:&mut fmt::Formatter)->fmt::Result{write!(f,\"\")} }";
        let p = pf(src);
        let fmts: Vec<_> = p
            .function_defs
            .iter()
            .filter(|d| d.id.fn_name == "fmt")
            .collect();
        assert_eq!(fmts.len(), 2);
        assert_ne!(fmts[0].id, fmts[1].id);
    }

    #[test]
    fn p4b_two_inherent_blocks_same_type() {
        let p = pf("struct Foo; impl Foo { fn a() {} } impl Foo { fn b() {} }");
        let a = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "a")
            .unwrap();
        let b = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "b")
            .unwrap();
        assert_eq!(a.id.impl_context, ImplContext::Inherent("Foo".into()));
        assert_eq!(b.id.impl_context, ImplContext::Inherent("Foo".into()));
        assert_ne!(a.id.fn_def_index, b.id.fn_def_index);
    }

    #[test]
    fn p5_inherent_vs_trait_distinct() {
        let src = "use std::fmt; struct Foo; impl Foo { fn fmt(&self){} } impl fmt::Display for Foo { fn fmt(&self,f:&mut fmt::Formatter)->fmt::Result{write!(f,\"\")} }";
        let p = pf(src);
        let fmts: Vec<_> = p
            .function_defs
            .iter()
            .filter(|d| d.id.fn_name == "fmt")
            .collect();
        assert_eq!(fmts.len(), 2);
        assert_ne!(fmts[0].id.impl_context, fmts[1].id.impl_context);
    }

    #[test]
    fn p6_generic_inherent_distinct() {
        let p = pf(
            "struct C<T>(T); impl C<u32> { fn process(&self){} } impl C<String> { fn process(&self){} }",
        );
        let ps: Vec<_> = p
            .function_defs
            .iter()
            .filter(|d| d.id.fn_name == "process")
            .collect();
        assert_eq!(ps.len(), 2);
        assert_ne!(ps[0].id.impl_context, ps[1].id.impl_context);
    }

    #[test]
    fn p7_generic_trait_impl() {
        let p = pf("struct Foo; impl Into<u32> for Foo { fn into(self)->u32{0} }");
        let d = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "into")
            .unwrap();
        match &d.id.impl_context {
            ImplContext::TraitImpl {
                trait_repr,
                type_repr,
            } => {
                assert!(trait_repr.contains("Into"));
                assert_eq!(type_repr, "Foo");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn p8_impl_generic_param_absent() {
        let p = pf("struct C<T>(T); impl<T> C<T> { fn get(&self){} }");
        let d = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "get")
            .unwrap();
        assert_eq!(d.id.impl_context, ImplContext::Inherent("C<T>".into()));
    }

    #[test]
    fn p9_lifetime_stripped() {
        let p = pf("struct W<'a,T>(&'a T); impl<'a,T> W<'a,T> { fn new(v:&'a T)->Self{W(v)} }");
        let d = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "new")
            .unwrap();
        let repr = match &d.id.impl_context {
            ImplContext::Inherent(s) => s.clone(),
            other => panic!("{other:?}"),
        };
        assert!(!repr.contains("'a"), "lifetime must be stripped: {repr}");
        assert!(repr.contains('W'), "type name must remain: {repr}");
    }

    #[test]
    fn p10_inline_mod_path() {
        let p = pf("mod foo { fn bar() {} }");
        let d = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "bar")
            .unwrap();
        assert_eq!(d.id.mod_path, vec!["foo".to_string()]);
    }

    #[test]
    fn p11_nested_mod_path() {
        let p = pf("mod a { mod b { fn c() {} } }");
        let d = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "c")
            .unwrap();
        assert_eq!(d.id.mod_path, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn p11b_fn_def_index_monotone() {
        let p = pf("fn first(){} impl Foo { fn second(){} fn third(){} } fn fourth(){}");
        let idx = |name: &str| {
            p.function_defs
                .iter()
                .find(|d| d.id.fn_name == name)
                .unwrap()
                .id
                .fn_def_index
        };
        assert_eq!(idx("first"), 0);
        assert_eq!(idx("second"), 1);
        assert_eq!(idx("third"), 2);
        assert_eq!(idx("fourth"), 3);
    }

    #[test]
    fn p12_crate_id_propagated() {
        let cid = CrateId {
            root_file: "src/lib.rs".into(),
            confidence: CrateConfidence::Conventional,
        };
        let p = parse_file_full("fn foo(){}", "src/lib.rs", cid.clone(), vec![], "src/").unwrap();
        assert_eq!(p.function_defs[0].id.crate_id, cid);
    }

    #[test]
    fn p13_duplicate_free_fn_distinct_symbols() {
        let p = pf("fn process(){let x=1;} fn process(){let y=2;}");
        let ps: Vec<_> = p
            .function_defs
            .iter()
            .filter(|d| d.id.fn_name == "process")
            .collect();
        assert_eq!(ps.len(), 2);
        assert_ne!(ps[0].id, ps[1].id);
    }

    #[test]
    fn p14_duplicate_method_distinct_symbols() {
        let p = pf("struct Foo; impl Foo { fn save(&self){} fn save(&self){} }");
        let ss: Vec<_> = p
            .function_defs
            .iter()
            .filter(|d| d.id.fn_name == "save")
            .collect();
        assert_eq!(ss.len(), 2);
        assert_ne!(ss[0].id, ss[1].id);
    }

    #[test]
    fn p15_unowned_symbol_uses_sentinel_crate_id() {
        let p = parse_file_full(
            "fn helper(){}",
            "src/unused.rs",
            CrateId::unowned(),
            vec![],
            "src/",
        )
        .unwrap();
        assert!(p.function_defs[0].id.crate_id.is_unowned_sentinel());
        assert!(p.function_defs[0].id.mod_path.is_empty());
    }

    #[test]
    fn p16_fn_def_index_not_zero_for_non_first_fn() {
        let p = pf("fn a(){} fn b(){}");
        let b = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "b")
            .unwrap();
        assert_eq!(b.id.fn_def_index, 1);
    }

    // --- P-NL ---------------------------------------------------------------

    #[test]
    fn p_nl1_nested_local_fn_flagged() {
        let p = pf("fn outer() { fn inner() {} }");
        let outer = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "outer")
            .unwrap();
        let inner = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "inner")
            .unwrap();
        assert!(!outer.is_local_fn);
        assert!(inner.is_local_fn);
    }

    #[test]
    fn p_nl2_nested_local_fn_has_higher_index() {
        let p = pf("fn outer() { fn helper() {} }");
        let outer = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "outer")
            .unwrap();
        let helper = p
            .function_defs
            .iter()
            .find(|d| d.id.fn_name == "helper")
            .unwrap();
        assert!(helper.id.fn_def_index > outer.id.fn_def_index);
        assert!(helper.is_local_fn);
    }

    // --- C (call sites) -----------------------------------------------------

    #[test]
    fn c1_bare_free_call() {
        let p = pf("fn a() { b(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "b")
            .unwrap();
        assert_eq!(c.call_kind, CallKind::Free);
        assert_eq!(c.path_anchor, PathAnchor::None);
        assert!(!c.inside_closure);
    }

    #[test]
    fn c2_crate_anchored_call() {
        let p = pf("fn a() { crate::x::b::foo(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "foo")
            .unwrap();
        assert_eq!(c.path_anchor, PathAnchor::Crate);
        assert_eq!(c.path_prefix, vec!["x".to_string(), "b".to_string()]);
    }

    #[test]
    fn c3_self_anchored_call() {
        let p = pf("fn a() { self::foo(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "foo")
            .unwrap();
        assert_eq!(c.path_anchor, PathAnchor::SelfMod);
    }

    #[test]
    fn c4_super_anchored_call() {
        let p = pf("fn a() { super::foo(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "foo")
            .unwrap();
        assert!(matches!(c.path_anchor, PathAnchor::Super(_)));
    }

    #[test]
    fn c5_unknown_first_segment() {
        let p = pf("fn a() { somemod::b::foo(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "foo")
            .unwrap();
        assert_eq!(c.path_anchor, PathAnchor::Unknown);
    }

    #[test]
    fn c7_self_method_receiver() {
        let p = pf("struct Foo; impl Foo { fn a(&self){self.bar();} fn bar(&self){} }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "bar")
            .unwrap();
        assert_eq!(c.call_kind, CallKind::Method);
        assert!(c.receiver_is_self);
    }

    #[test]
    fn c8_non_self_receiver() {
        let p = pf("fn a(svc: &Svc) { svc.save(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "save")
            .unwrap();
        assert_eq!(c.call_kind, CallKind::Method);
        assert!(!c.receiver_is_self);
    }

    #[test]
    fn c9_chained_receiver_not_self() {
        let p = pf("struct Foo; impl Foo { fn a(&self){ self.inner.method(); } }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "method")
            .unwrap();
        assert!(!c.receiver_is_self);
    }

    #[test]
    fn c10_identifier_as_value_not_extracted() {
        let p = pf("fn a() { let _f = foo; }");
        assert!(
            p.raw_call_sites
                .iter()
                .filter(|c| c.callee_name == "foo")
                .count()
                == 0
        );
    }

    #[test]
    fn c12_call_site_location_correct() {
        let p = pf("fn a() {\n    b();\n}");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "b")
            .unwrap();
        assert_eq!(c.start_line, 2);
    }

    #[test]
    fn c13_two_calls_same_line() {
        let p = pf("fn a() { b(); c(); }");
        let b = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "b")
            .unwrap();
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "c")
            .unwrap();
        assert_eq!(b.start_line, c.start_line);
        assert_ne!(b.start_col, c.start_col);
    }

    #[test]
    fn c14_call_inside_closure_flagged() {
        let p = pf("fn f() { let _g = || { foo(); }; }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "foo")
            .unwrap();
        assert!(c.inside_closure);
    }

    // --- I (imports) --------------------------------------------------------

    #[test]
    fn i1_crate_import_separate_fields() {
        let p = pf("use crate::a::b::foo; fn x(){}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "foo").unwrap();
        assert_eq!(e.module_path, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(e.item_name, "foo");
        assert!(e.unresolvable_reason.is_none());
    }

    #[test]
    fn i2_renamed_fn_import() {
        let p = pf("use crate::a::foo as run; fn x(){}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "run").unwrap();
        assert_eq!(e.item_name, "foo");
        assert_eq!(e.module_path, vec!["a".to_string()]);
    }

    #[test]
    fn i3_glob_unresolvable() {
        let p = pf("use crate::a::*; fn x(){}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.item_name == "*").unwrap();
        assert_eq!(
            e.unresolvable_reason,
            Some(ImportUnresolvableReason::GlobImport)
        );
    }

    #[test]
    fn i4_self_import() {
        let p = parse_file_full(
            "use self::foo; fn f(){}",
            "src/x.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["x".into()],
            "src/",
        )
        .unwrap();
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "foo").unwrap();
        assert!(
            e.module_path.contains(&"x".to_string()),
            "{:?}",
            e.module_path
        );
    }

    #[test]
    fn i5_super_import() {
        let p = parse_file_full(
            "use super::foo; fn f(){}",
            "src/a/b.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["a".into(), "b".into()],
            "src/",
        )
        .unwrap();
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "foo").unwrap();
        assert_eq!(e.module_path, vec!["a".to_string()]);
    }

    #[test]
    fn i6_nested_use_tree() {
        let p = pf("use crate::a::{foo, bar}; fn x(){}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        assert!(s.imports.iter().any(|e| e.local_name == "foo"));
        assert!(s.imports.iter().any(|e| e.local_name == "bar"));
    }

    #[test]
    fn i7_child_not_inherit_parent() {
        let p = pf("use crate::x::f; mod child { fn g() { f(); } }");
        let child_scope = p
            .scopes
            .values()
            .find(|s| s.module_mod_path == vec!["child".to_string()])
            .unwrap();
        assert!(
            child_scope
                .imports
                .iter()
                .find(|e| e.local_name == "f")
                .is_none()
        );
    }

    #[test]
    fn i9_function_body_use_not_in_module_scope() {
        let p = pf("fn run() { use crate::x::foo; foo(); }");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        assert!(s.imports.iter().find(|e| e.local_name == "foo").is_none());
    }

    // --- Mod (module declarations) ------------------------------------------

    #[test]
    fn mod1_out_of_line_from_lib() {
        let p = pf("mod engine;");
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "engine")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/engine.rs");
        assert_eq!(d.candidate_paths[1], "src/engine/mod.rs");
        assert_eq!(d.declared_mod_path, vec!["engine".to_string()]);
        assert!(!d.has_path_attribute);
    }

    #[test]
    fn mod6_inline_containing_out_of_line() {
        let p = pf("mod outer { mod inner; }");
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "inner")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/outer/inner.rs");
        assert_eq!(
            d.declared_mod_path,
            vec!["outer".to_string(), "inner".to_string()]
        );
    }

    #[test]
    fn mod7_nested_inline_in_lib() {
        let p = pf("mod a { mod b { mod c; } }");
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "c")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/a/b/c.rs");
    }

    #[test]
    fn mod8_path_attribute_flagged() {
        let p = pf("#[path=\"custom.rs\"]\nmod name;");
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "name")
            .unwrap();
        assert!(d.has_path_attribute);
    }

    // --- Sh (shadowing — verify call site flags) ----------------------------

    #[test]
    fn sh10_closure_call_flagged_inside_closure() {
        let p = pf("fn outer() { let _ = |save: fn()| { save(); }; }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "save")
            .unwrap();
        assert!(c.inside_closure);
    }

    // --- normalize_type_repr ------------------------------------------------

    #[test]
    fn normalize_basic_type() {
        assert_eq!(normalize_type_repr("Foo"), "Foo");
    }

    #[test]
    fn normalize_generic_whitespace() {
        assert_eq!(normalize_type_repr("Container< u32 >"), "Container<u32>");
    }

    #[test]
    fn normalize_lifetime_stripped() {
        let r = normalize_type_repr("Wrapper<'a, T>");
        assert!(!r.contains("'a"), "lifetime must be stripped: {r}");
        assert!(r.contains('T'), "T must remain: {r}");
    }

    // -----------------------------------------------------------------------
    // C6, C11 — missing call-site tests
    // -----------------------------------------------------------------------

    #[test]
    fn c6_local_mod_first_segment() {
        // `inner::foo()` where `mod inner { }` exists in scope → anchor LocalMod
        // The parser records `anchor Unknown` for unrecognised first segments;
        // LocalMod distinction is currently made at graph resolution time (Step 2c)
        // when the resolver checks whether the first segment matches a declared
        // inline module. At the parser level we extract the qualified call.
        let p = pf("mod inner { } fn a() { inner::foo(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "foo")
            .unwrap();
        // path_prefix must contain "inner" so the resolver can check it
        assert!(
            c.path_prefix.contains(&"inner".to_string()),
            "path_prefix must contain 'inner': {:?}",
            c.path_prefix
        );
        assert_eq!(c.call_kind, CallKind::Free);
    }

    #[test]
    fn c11_scope_id_assigned_to_inner_call() {
        // Call inside `mod inner { fn f() { bar(); } }` must carry a scope_id
        // that belongs to the inner module's scope, not the root scope.
        let p = pf("fn bar() {} mod inner { fn f() { bar(); } }");
        let call = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "bar")
            .unwrap();
        let inner_scope = p
            .scopes
            .values()
            .find(|s| s.module_mod_path == vec!["inner".to_string()]);
        assert!(inner_scope.is_some(), "inner scope must exist");
        // The call's scope_id must NOT be the root scope
        assert_ne!(
            call.scope_id, p.root_scope_id,
            "call inside inner module must not carry root scope_id"
        );
    }

    // -----------------------------------------------------------------------
    // I8, I10 — missing import tests
    // -----------------------------------------------------------------------

    #[test]
    fn i8_explicit_module_alias() {
        // `use crate::services as svc` — last segment is an alias for a path
        // The parser records this as a ModuleAliasEntry (alias classification
        // is deferred to Step 5b in graph.rs; here we verify the ImportEntry
        // is recorded with the alias as local_name).
        let p = pf("use crate::services as svc; fn x() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        // Parser records it as an ImportEntry with local_name "svc"
        let e = s.imports.iter().find(|e| e.local_name == "svc").unwrap();
        // module_path should be ["services"] or similar (the path before the alias)
        assert!(
            !e.module_path.is_empty() || e.item_name == "svc" || e.item_name == "services",
            "alias import must be recorded: {:?}",
            e
        );
    }

    #[test]
    fn i10_unaliased_import_recorded() {
        // `use crate::a::b` — recorded as ImportEntry with local_name "b"
        // Ambiguous classification (fn vs module) is resolved in Step 5b.
        // Here we just verify the import is recorded.
        let p = pf("use crate::a::b; fn x() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "b").unwrap();
        assert_eq!(e.item_name, "b");
        assert_eq!(e.module_path, vec!["a".to_string()]);
    }

    // -----------------------------------------------------------------------
    // Mod2–5, Mod9–11, Mod-Bin1–2 — missing module declaration tests
    // -----------------------------------------------------------------------

    #[test]
    fn mod2_out_of_line_from_main() {
        let p = parse_file_full(
            "mod engine;",
            "src/main.rs",
            CrateId {
                root_file: "src/main.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec![],
            "src/",
        )
        .unwrap();
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "engine")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/engine.rs");
        assert_eq!(d.candidate_paths[1], "src/engine/mod.rs");
    }

    #[test]
    fn mod3_out_of_line_from_engine_rs() {
        // src/engine.rs (owned at ["engine"]) declares `mod core;`
        // candidates: src/engine/core.rs and src/engine/core/mod.rs
        let p = parse_file_full(
            "mod core;",
            "src/engine.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["engine".into()],
            "src/",
        )
        .unwrap();
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "core")
            .unwrap();
        assert_eq!(
            d.candidate_paths[0], "src/engine/core.rs",
            "candidate: {:?}",
            d.candidate_paths
        );
        assert_eq!(d.candidate_paths[1], "src/engine/core/mod.rs");
        assert_eq!(
            d.declared_mod_path,
            vec!["engine".to_string(), "core".to_string()]
        );
    }

    #[test]
    fn mod4_out_of_line_from_engine_modrs() {
        // src/engine/mod.rs (owned at ["engine"]) declares `mod core;`
        // same candidates as mod3
        let p = parse_file_full(
            "mod core;",
            "src/engine/mod.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["engine".into()],
            "src/",
        )
        .unwrap();
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "core")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/engine/core.rs");
        assert_eq!(d.candidate_paths[1], "src/engine/core/mod.rs");
    }

    #[test]
    fn mod5_out_of_line_from_engine_core_rs() {
        // src/engine/core.rs (owned at ["engine","core"]) declares `mod utils;`
        // candidates: src/engine/core/utils.rs and src/engine/core/utils/mod.rs
        let p = parse_file_full(
            "mod utils;",
            "src/engine/core.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["engine".into(), "core".into()],
            "src/",
        )
        .unwrap();
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "utils")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/engine/core/utils.rs");
        assert_eq!(d.candidate_paths[1], "src/engine/core/utils/mod.rs");
    }

    #[test]
    fn mod9_inline_in_engine_modrs() {
        // src/engine/mod.rs (owned at ["engine"]) has `mod utils { mod helpers; }`
        // helpers logical path = ["engine","utils","helpers"]
        // candidates: src/engine/utils/helpers.rs and src/engine/utils/helpers/mod.rs
        let p = parse_file_full(
            "mod utils { mod helpers; }",
            "src/engine/mod.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["engine".into()],
            "src/",
        )
        .unwrap();
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "helpers")
            .unwrap();
        assert_eq!(
            d.candidate_paths[0], "src/engine/utils/helpers.rs",
            "candidate: {:?}",
            d.candidate_paths
        );
        assert_eq!(
            d.declared_mod_path,
            vec![
                "engine".to_string(),
                "utils".to_string(),
                "helpers".to_string()
            ]
        );
    }

    #[test]
    fn mod10_ambiguous_both_candidates_present() {
        // When both name.rs and name/mod.rs would exist — the declaration itself
        // is generated correctly; ambiguity is detected by graph.rs when it checks
        // which files are present in the snapshot. Here we just verify both
        // candidate paths are computed correctly.
        let p = pf("mod engine;");
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "engine")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/engine.rs");
        assert_eq!(d.candidate_paths[1], "src/engine/mod.rs");
        assert!(!d.has_path_attribute);
    }

    #[test]
    fn mod11_file_not_found_candidate_paths_still_computed() {
        // Even for a module that won't resolve (missing file), candidate paths
        // are computed deterministically so graph.rs can report FileNotFound.
        let p = pf("mod nonexistent_module_xyz;");
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "nonexistent_module_xyz")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/nonexistent_module_xyz.rs");
        assert_eq!(d.candidate_paths[1], "src/nonexistent_module_xyz/mod.rs");
    }

    #[test]
    fn mod_bin1_out_of_line_from_bin_worker() {
        // src/bin/worker.rs (root_dir = "src/bin/") declares `mod utils;`
        // candidates: src/bin/utils.rs and src/bin/utils/mod.rs
        let p = parse_file_full(
            "mod utils;",
            "src/bin/worker.rs",
            CrateId {
                root_file: "src/bin/worker.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec![],
            "src/bin/",
        )
        .unwrap();
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "utils")
            .unwrap();
        assert_eq!(
            d.candidate_paths[0], "src/bin/utils.rs",
            "compiler-verified: mod utils in src/bin/worker.rs → src/bin/utils.rs"
        );
        assert_eq!(d.candidate_paths[1], "src/bin/utils/mod.rs");
    }

    #[test]
    fn mod_bin2_inline_mod_in_bin_worker() {
        // src/bin/worker.rs has `mod net { mod http; }`
        // candidates: src/bin/net/http.rs and src/bin/net/http/mod.rs
        let p = parse_file_full(
            "mod net { mod http; }",
            "src/bin/worker.rs",
            CrateId {
                root_file: "src/bin/worker.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec![],
            "src/bin/",
        )
        .unwrap();
        let d = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "http")
            .unwrap();
        assert_eq!(d.candidate_paths[0], "src/bin/net/http.rs");
        assert_eq!(d.candidate_paths[1], "src/bin/net/http/mod.rs");
        assert_eq!(
            d.declared_mod_path,
            vec!["net".to_string(), "http".to_string()]
        );
    }

    // -----------------------------------------------------------------------
    // Sh1–Sh9 — shadowing body analysis (now that body_analysis is populated)
    // -----------------------------------------------------------------------

    fn get_fn<'a>(p: &'a ParsedFile, name: &str) -> &'a FunctionDef {
        p.function_defs
            .iter()
            .find(|d| d.id.fn_name == name)
            .unwrap_or_else(|| panic!("function '{name}' not found"))
    }

    #[test]
    fn sh1_parameter_shadow() {
        let p = pf("fn run(save: fn()) { save(); }");
        let d = get_fn(&p, "run");
        assert!(
            d.body_analysis.shadow_names.contains("save"),
            "parameter 'save' must be in shadow_names"
        );
    }

    #[test]
    fn sh2_immediate_let_shadow() {
        let p = pf("fn run() { let save = || {}; save(); }");
        let d = get_fn(&p, "run");
        assert!(
            d.body_analysis.shadow_names.contains("save"),
            "let binding 'save' must be in shadow_names"
        );
    }

    #[test]
    fn sh3_nested_block_let_shadow() {
        let p = pf("fn run() { { let save = 1; } let _x = 2; }");
        let d = get_fn(&p, "run");
        assert!(
            d.body_analysis.shadow_names.contains("save"),
            "nested block let 'save' must be in shadow_names"
        );
    }

    #[test]
    fn sh4_no_shadow_no_local_binding() {
        let p = pf("fn run() { let _x = 1; }");
        let d = get_fn(&p, "run");
        assert!(
            !d.body_analysis.shadow_names.contains("save"),
            "no binding named 'save' should exist"
        );
        assert!(!d.body_analysis.has_unsupported_bindings);
        assert!(!d.body_analysis.has_unsupported_params);
        assert!(!d.body_analysis.has_function_body_use);
    }

    #[test]
    fn sh5_closure_param_not_outer_shadow() {
        // `|save: fn()| { save(); }` — closure parameter must NOT appear in
        // the enclosing function's shadow_names
        let p = pf("fn run() { let _ = |save: fn()| { let _r = save; }; }");
        let d = get_fn(&p, "run");
        assert!(
            !d.body_analysis.shadow_names.contains("save"),
            "closure param must not leak into outer shadow_names"
        );
    }

    #[test]
    fn sh6_for_loop_sets_unsupported_bindings() {
        let p = pf("fn run(items: &[i32]) { for _x in items.iter() {} }");
        let d = get_fn(&p, "run");
        assert!(
            d.body_analysis.has_unsupported_bindings,
            "for loop must set has_unsupported_bindings"
        );
    }

    #[test]
    fn sh7_if_let_sets_unsupported_bindings() {
        let p = pf("fn run(val: Option<i32>) { if let Some(_x) = val {} }");
        let d = get_fn(&p, "run");
        assert!(
            d.body_analysis.has_unsupported_bindings,
            "if let must set has_unsupported_bindings"
        );
    }

    #[test]
    fn sh8_destructuring_let_sets_unsupported_bindings() {
        let p = pf("fn run(pair: (i32,i32)) { let (_a, _b) = pair; }");
        let d = get_fn(&p, "run");
        assert!(
            d.body_analysis.has_unsupported_bindings,
            "destructuring let must set has_unsupported_bindings"
        );
    }

    #[test]
    fn sh9_unsupported_param_pattern() {
        let p = pf("fn run((_a, _b): (i32, i32)) {}");
        let d = get_fn(&p, "run");
        assert!(
            d.body_analysis.has_unsupported_params,
            "tuple param pattern must set has_unsupported_params"
        );
    }

    // -----------------------------------------------------------------------
    // Al1–Al9 — module alias tests
    // -----------------------------------------------------------------------

    #[test]
    fn al1_explicit_module_alias_recorded() {
        // `use crate::services as svc` — recorded in imports with local_name "svc"
        let p = pf("use crate::services as svc; fn x() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "svc");
        assert!(e.is_some(), "alias 'svc' must be in imports");
    }

    #[test]
    fn al2_explicit_fn_alias_known_fn() {
        // `use crate::svc::save as s` → ImportEntry { "s", ["svc"], "save" }
        let p = pf("use crate::svc::save as s; fn x() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "s").unwrap();
        assert_eq!(e.item_name, "save");
        assert_eq!(e.module_path, vec!["svc".to_string()]);
    }

    #[test]
    fn al3_explicit_alias_recorded() {
        // `use crate::a::b as x` — recorded; ambiguity resolved in Step 5b
        let p = pf("use crate::a::b as x; fn f() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "x");
        assert!(e.is_some(), "aliased import 'x' must be recorded");
    }

    #[test]
    fn al4_nested_tree_with_alias() {
        // `use crate::{a::foo as f, b::bar}` → two entries
        let p = pf("use crate::{a::foo as f, b::bar}; fn x() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let f_entry = s.imports.iter().find(|e| e.local_name == "f").unwrap();
        assert_eq!(f_entry.item_name, "foo");
        assert_eq!(f_entry.module_path, vec!["a".to_string()]);
        let bar_entry = s.imports.iter().find(|e| e.local_name == "bar").unwrap();
        assert_eq!(bar_entry.item_name, "bar");
    }

    #[test]
    fn al5_module_alias_produces_qualified_call_anchor() {
        // `use crate::svc as s; s::save()` — call has path_prefix ["s"]
        // so graph.rs can look up "s" in module_aliases
        let p = pf("use crate::svc as s; fn f() { s::save(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "save")
            .unwrap();
        // path_prefix must contain "s" so the resolver finds the alias
        assert!(
            c.path_prefix.contains(&"s".to_string()),
            "path_prefix must include 's': {:?}",
            c.path_prefix
        );
    }

    #[test]
    fn al6_duplicate_alias_both_recorded() {
        // `use crate::a as x; use crate::b as x;` — both recorded; graph.rs detects duplicate
        let p = pf("use crate::a as x; use crate::b as x; fn f() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let xs: Vec<_> = s.imports.iter().filter(|e| e.local_name == "x").collect();
        assert_eq!(xs.len(), 2, "both duplicate imports must be recorded");
    }

    #[test]
    fn al7_alias_name_in_shadow_check_path_prefix() {
        // `fn f() { let svc = 1; svc::method(); }` — "svc" is in shadow_names
        // so graph.rs Rule 0 will flag the call as PossibleLocalShadow
        let p = pf("fn f() { let svc = 1; let _ = svc; }");
        let d = get_fn(&p, "f");
        assert!(
            d.body_analysis.shadow_names.contains("svc"),
            "let binding 'svc' must be in shadow_names"
        );
    }

    #[test]
    fn al8_multi_segment_alias_call_path_recorded() {
        // `use crate::a as x; x::b::foo()` — path_prefix = ["x","b"], callee = "foo"
        // graph.rs will reject this as AliasPathTooComplex; here just verify extraction
        let p = pf("use crate::a as x; fn f() { x::b::foo(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "foo")
            .unwrap();
        assert!(
            c.path_prefix.contains(&"x".to_string()),
            "path_prefix must include 'x': {:?}",
            c.path_prefix
        );
        assert!(
            c.path_prefix.contains(&"b".to_string()),
            "path_prefix must include 'b': {:?}",
            c.path_prefix
        );
    }

    #[test]
    fn al9_unaliased_import_item_recorded() {
        // `use crate::a::foo` → ImportEntry { local_name: "foo", module_path: ["a"], item_name: "foo" }
        let p = pf("use crate::a::foo; fn x() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "foo").unwrap();
        assert_eq!(e.item_name, "foo");
        assert_eq!(e.module_path, vec!["a".to_string()]);
        assert!(e.unresolvable_reason.is_none());
    }

    // -----------------------------------------------------------------------
    // Stabilization regression tests (A–G)
    // -----------------------------------------------------------------------

    // --- A: Conditionals & let patterns -------------------------------------

    #[test]
    fn reg_a_plain_if_does_not_set_unsupported_bindings() {
        let p = pf("fn run(flag: bool) { if flag { let x = 1; let _ = x; } }");
        let d = get_fn(&p, "run");
        assert!(!d.body_analysis.has_unsupported_bindings);
        assert!(d.body_analysis.shadow_names.contains("x"));
        assert!(!d.body_analysis.shadow_names.contains("_"));
    }

    #[test]
    fn reg_a_plain_while_does_not_set_unsupported_bindings() {
        let p = pf("fn run(mut cond: bool) { while cond { cond = false; } }");
        let d = get_fn(&p, "run");
        assert!(!d.body_analysis.has_unsupported_bindings);
        assert!(d.body_analysis.shadow_names.contains("cond"));
    }

    #[test]
    fn reg_a_while_let_sets_unsupported_bindings() {
        let p = pf(
            "fn run(mut val: Option<i32>) { while let Some(x) = val { let _ = x; val = None; } }",
        );
        let d = get_fn(&p, "run");
        assert!(d.body_analysis.has_unsupported_bindings);
    }

    #[test]
    fn reg_a_if_let_chain_sets_unsupported_bindings() {
        let p = pf(
            "fn run(flag: bool, val: Option<i32>) { if flag && let Some(x) = val { let _ = x; } }",
        );
        let d = get_fn(&p, "run");
        assert!(d.body_analysis.has_unsupported_bindings);
    }

    #[test]
    fn reg_a_wildcard_let_is_not_binding_or_unsupported() {
        let p = pf("fn run() { let _ = 42; }");
        let d = get_fn(&p, "run");
        assert!(!d.body_analysis.has_unsupported_bindings);
        assert!(d.body_analysis.shadow_names.is_empty());
    }

    #[test]
    fn reg_a_ref_let_and_ref_mut_let_record_shadow_names() {
        let p = pf("fn run(mut v: i32) { let ref a = v; let ref mut b = v; let _ = (a, b); }");
        let d = get_fn(&p, "run");
        assert!(!d.body_analysis.has_unsupported_bindings);
        assert!(d.body_analysis.shadow_names.contains("a"));
        assert!(d.body_analysis.shadow_names.contains("b"));
    }

    #[test]
    fn reg_a_let_else_sets_unsupported_bindings() {
        let p = pf("fn run(v: Option<i32>) -> i32 { let Some(x) = v else { return 0; }; x }");
        let d = get_fn(&p, "run");
        assert!(d.body_analysis.has_unsupported_bindings);
    }

    #[test]
    fn reg_a_mut_param_recorded_in_shadow_names() {
        let p = pf("fn run(mut save: i32) { save += 1; }");
        let d = get_fn(&p, "run");
        assert!(!d.body_analysis.has_unsupported_params);
        assert!(d.body_analysis.shadow_names.contains("save"));
    }

    #[test]
    fn reg_a_wildcard_parameter_is_supported() {
        let p = pf("fn process(_: i32) {}");
        let d = get_fn(&p, "process");

        assert!(!d.body_analysis.has_unsupported_params);
        assert!(!d.body_analysis.shadow_names.contains("_"));
    }

    // --- B: Nested local function isolation ---------------------------------

    #[test]
    fn reg_b_nested_fn_does_not_leak_into_outer_analysis() {
        let src = r#"
fn outer() {
    let outer_var = 1;
    fn inner(save: i32, (a, b): (i32, i32)) {
        use crate::something::helper;
        let inner_var = 2;
        for _i in 0..1 {}
        let _ = (save, a, b, inner_var);
    }
    let _ = outer_var;
    inner(0, (0, 0));
}
"#;
        let p = pf(src);
        let outer = get_fn(&p, "outer");
        let inner = get_fn(&p, "inner");

        assert!(!outer.is_local_fn);
        assert!(outer.body_analysis.shadow_names.contains("outer_var"));
        assert!(!outer.body_analysis.shadow_names.contains("save"));
        assert!(!outer.body_analysis.shadow_names.contains("inner_var"));
        assert!(!outer.body_analysis.has_unsupported_bindings);
        assert!(!outer.body_analysis.has_unsupported_params);
        assert!(!outer.body_analysis.has_function_body_use);

        assert!(inner.is_local_fn);
        assert!(inner.body_analysis.shadow_names.contains("save"));
        assert!(inner.body_analysis.shadow_names.contains("inner_var"));
        assert!(inner.body_analysis.has_unsupported_bindings);
        assert!(inner.body_analysis.has_unsupported_params);
        assert!(inner.body_analysis.has_function_body_use);
    }

    // --- C: Rust use-tree parsing -------------------------------------------

    #[test]
    fn reg_c_super_beyond_crate_root_single_and_multiple() {
        let p_root = parse_file_full(
            "use super::foo; fn f() {}",
            "src/lib.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec![],
            "src/",
        )
        .unwrap();
        let s_root = p_root.scopes.get(&p_root.root_scope_id).unwrap();
        let e_root = s_root
            .imports
            .iter()
            .find(|e| e.local_name == "foo")
            .unwrap();
        assert_eq!(
            e_root.unresolvable_reason,
            Some(ImportUnresolvableReason::SuperBeyondCrateRoot)
        );
        assert!(e_root.module_path.is_empty());

        let p_nested = parse_file_full(
            "use super::super::foo; fn f() {}",
            "src/a.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["a".into()],
            "src/",
        )
        .unwrap();
        let s_nested = p_nested.scopes.get(&p_nested.root_scope_id).unwrap();
        let e_nested = s_nested
            .imports
            .iter()
            .find(|e| e.local_name == "foo")
            .unwrap();
        assert_eq!(
            e_nested.unresolvable_reason,
            Some(ImportUnresolvableReason::SuperBeyondCrateRoot)
        );
        assert!(e_nested.module_path.is_empty());
    }

    #[test]
    fn reg_c_super_super_within_crate_root_resolves() {
        let p = parse_file_full(
            "use super::super::foo; fn f() {}",
            "src/a/b.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["a".into(), "b".into()],
            "src/",
        )
        .unwrap();
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.local_name == "foo").unwrap();
        assert_eq!(e.item_name, "foo");
        assert!(e.module_path.is_empty());
        assert!(e.unresolvable_reason.is_none());
    }

    #[test]
    fn reg_c_wildcard_preserves_module_path() {
        let p = pf("use crate::a::*; fn f() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();
        let e = s.imports.iter().find(|e| e.item_name == "*").unwrap();
        assert_eq!(e.module_path, vec!["a".to_string()]);
        assert_eq!(
            e.unresolvable_reason,
            Some(ImportUnresolvableReason::GlobImport)
        );
    }

    #[test]
    fn reg_c_crate_vs_external_path_anchor() {
        let p = pf("use crate::a::foo; use std::a::bar; fn f() {}");
        let s = p.scopes.get(&p.root_scope_id).unwrap();

        let foo = s.imports.iter().find(|e| e.local_name == "foo").unwrap();
        assert_eq!(foo.module_path, vec!["a".to_string()]);
        assert_eq!(foo.item_name, "foo");
        assert!(foo.unresolvable_reason.is_none());

        let bar = s.imports.iter().find(|e| e.local_name == "bar").unwrap();
        assert_eq!(bar.module_path, vec!["std".to_string(), "a".to_string()]);
        assert_eq!(bar.item_name, "bar");
        assert_eq!(
            bar.unresolvable_reason,
            Some(ImportUnresolvableReason::UnknownPathAnchor)
        );
    }

    #[test]
    fn reg_c_nested_use_tree_self_uses_prefix_not_mod_path() {
        let p = parse_file_full(
            "use crate::a::{self, foo}; fn f() {}",
            "src/x.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["x".into()],
            "src/",
        )
        .unwrap();
        let s = p.scopes.get(&p.root_scope_id).unwrap();

        let mod_a = s.imports.iter().find(|e| e.local_name == "a").unwrap();
        assert_eq!(mod_a.item_name, "a");
        assert!(mod_a.module_path.is_empty());
        assert!(mod_a.unresolvable_reason.is_none());

        let foo = s.imports.iter().find(|e| e.local_name == "foo").unwrap();
        assert_eq!(foo.item_name, "foo");
        assert_eq!(foo.module_path, vec!["a".to_string()]);
        assert!(foo.unresolvable_reason.is_none());
    }

    #[test]
    fn reg_c_nested_use_tree_combinations() {
        let src = r#"
use crate::a::{self, b::{self, c, *}, d as e};
use {crate::m::one, std::io::Read};
fn f() {}
"#;
        let p = parse_file_full(
            src,
            "src/x.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec!["x".into()],
            "src/",
        )
        .unwrap();
        let s = p.scopes.get(&p.root_scope_id).unwrap();

        let a = s.imports.iter().find(|e| e.local_name == "a").unwrap();
        assert!(a.module_path.is_empty());
        assert!(a.unresolvable_reason.is_none());

        let b = s.imports.iter().find(|e| e.local_name == "b").unwrap();
        assert_eq!(b.module_path, vec!["a".to_string()]);
        assert!(b.unresolvable_reason.is_none());

        let c = s.imports.iter().find(|e| e.local_name == "c").unwrap();
        assert_eq!(c.module_path, vec!["a".to_string(), "b".to_string()]);
        assert!(c.unresolvable_reason.is_none());

        let glob = s.imports.iter().find(|e| e.item_name == "*").unwrap();
        assert_eq!(glob.module_path, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(
            glob.unresolvable_reason,
            Some(ImportUnresolvableReason::GlobImport)
        );

        let e = s.imports.iter().find(|e| e.local_name == "e").unwrap();
        assert_eq!(e.item_name, "d");
        assert_eq!(e.module_path, vec!["a".to_string()]);
        assert!(e.unresolvable_reason.is_none());

        let one = s.imports.iter().find(|e| e.local_name == "one").unwrap();
        assert_eq!(one.module_path, vec!["m".to_string()]);
        assert!(one.unresolvable_reason.is_none());

        let read = s.imports.iter().find(|e| e.local_name == "Read").unwrap();
        assert_eq!(read.module_path, vec!["std".to_string(), "io".to_string()]);
        assert_eq!(
            read.unresolvable_reason,
            Some(ImportUnresolvableReason::UnknownPathAnchor)
        );
    }

    // --- D: Exact #[path] attribute detection -------------------------------

    #[test]
    fn reg_d_path_attribute_exact_syntax_match() {
        let src = r#"
#[path = "custom.rs"]
mod custom;

#[cfg(feature = "filepath")]
mod gated;

#[doc = "path module"]
mod documented;
"#;
        let p = pf(src);

        let custom = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "custom")
            .unwrap();
        assert!(custom.has_path_attribute);

        let gated = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "gated")
            .unwrap();
        assert!(!gated.has_path_attribute);

        let documented = p
            .mod_declarations
            .iter()
            .find(|d| d.declared_name == "documented")
            .unwrap();
        assert!(!documented.has_path_attribute);
    }

    // --- E: Generic and turbofish call paths --------------------------------

    #[test]
    fn reg_e_turbofish_call_preserves_type_prefix() {
        let src = r#"
fn f() {
    Foo::<u32>::new();
    module::Foo::<String>::create();
    crate::module::Foo::<String>::build();
}
"#;
        let p = pf(src);

        let new_call = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "new")
            .unwrap();
        assert_eq!(new_call.path_prefix, vec!["Foo".to_string()]);
        assert_eq!(new_call.path_anchor, PathAnchor::Unknown);

        let create_call = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "create")
            .unwrap();
        assert_eq!(
            create_call.path_prefix,
            vec!["module".to_string(), "Foo".to_string()]
        );
        assert_eq!(create_call.path_anchor, PathAnchor::Unknown);

        let build_call = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "build")
            .unwrap();
        assert_eq!(
            build_call.path_prefix,
            vec!["module".to_string(), "Foo".to_string()]
        );
        assert_eq!(build_call.path_anchor, PathAnchor::Crate);
    }

    #[test]
    fn reg_e_double_super_call_anchor() {
        let p = pf("fn f() { super::super::foo(); }");
        let c = p
            .raw_call_sites
            .iter()
            .find(|c| c.callee_name == "foo")
            .unwrap();
        assert_eq!(c.path_anchor, PathAnchor::Super(2));
        assert!(c.path_prefix.is_empty());
    }

    // --- F: Lifetime normalization ------------------------------------------

    #[test]
    fn reg_f_normalize_shared_and_mut_references() {
        assert_eq!(normalize_type_repr("&'a Foo"), "&Foo");
        assert_eq!(normalize_type_repr("& 'a Foo"), "&Foo");
        assert_eq!(normalize_type_repr("&'a mut Foo"), "&mut Foo");
        assert_eq!(normalize_type_repr("&mut Foo"), "&mut Foo");
    }

    #[test]
    fn reg_f_normalize_multiple_lifetimes_and_nested_generics() {
        assert_eq!(normalize_type_repr("Pair<'a, 'b, T>"), "Pair<T>");
        assert_eq!(normalize_type_repr("Pair<T, 'a, U>"), "Pair<T,U>");
        assert_eq!(normalize_type_repr("Pair<T, 'a>"), "Pair<T>");
        assert_eq!(
            normalize_type_repr("HashMap<&'a str, &'b mut Vec<&'c T>>"),
            "HashMap<&str,&mut Vec<&T>>"
        );
        assert_eq!(
            normalize_type_repr("Wrapper<'a, &'b Foo<'c, U>>"),
            "Wrapper<&Foo<U>>"
        );
    }

    // --- G: Module root path normalization ----------------------------------

    #[test]
    fn reg_g_root_dir_with_and_without_trailing_slash_match() {
        let without_slash = parse_file_full(
            "mod engine; mod outer { mod inner; }",
            "src/lib.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec![],
            "src",
        )
        .unwrap();

        let with_slash = parse_file_full(
            "mod engine; mod outer { mod inner; }",
            "src/lib.rs",
            CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            vec![],
            "src/",
        )
        .unwrap();

        let paths_without: Vec<_> = without_slash
            .mod_declarations
            .iter()
            .map(|d| d.candidate_paths.clone())
            .collect();
        let paths_with: Vec<_> = with_slash
            .mod_declarations
            .iter()
            .map(|d| d.candidate_paths.clone())
            .collect();

        assert_eq!(paths_without, paths_with);
        assert_eq!(
            paths_without[0],
            ["src/engine.rs".to_string(), "src/engine/mod.rs".to_string()]
        );
        assert_eq!(
            paths_without[1],
            [
                "src/outer/inner.rs".to_string(),
                "src/outer/inner/mod.rs".to_string()
            ]
        );
    }
}

// ===========================================================================
// PHASE 3, Step 3a — AST-based inline test discovery (read-only)
// ===========================================================================

/// Result of AST-based test-attribute inspection for a single Rust source file.
///
/// Represents static syntax presence only — never runtime test execution or
/// code coverage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestPresenceInfo {
    /// True if any `#[cfg(test)]` module or recognized test function was found.
    pub has_inline_tests: bool,
    /// Inline modules annotated with `#[cfg(test)]`, in pre-order source order.
    pub test_modules: Vec<TestModuleSpan>,
    /// Functions annotated with a recognized test attribute, in pre-order source order.
    pub test_functions: Vec<TestFunctionSpan>,
}

/// A `mod` item annotated with `#[cfg(test)]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestModuleSpan {
    pub name: String,
    pub start_line: u32,
    pub end_line: u32,
}

/// A `function_item` annotated with a recognized test attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestFunctionSpan {
    pub name: String,
    pub attribute: String,
    pub inside_cfg_test_mod: bool,
    pub start_line: u32,
    pub end_line: u32,
}

/// Inspect Rust source text using tree-sitter syntax nodes to detect
/// `#[cfg(test)]` modules and recognized test attributes:
/// `#[test]`, `#[tokio::test]`, `#[async_std::test]`, `#[rstest]`, and
/// `#[rstest::rstest]`.
///
/// Comments and string literals are never matched because only `attribute_item`
/// siblings attached to `mod_item` and `function_item` nodes are inspected.
pub fn find_test_items(source: &str) -> Result<TestPresenceInfo> {
    let mut ts_parser = tree_sitter::Parser::new();
    ts_parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .context("tree-sitter-rust grammar ABI mismatch")?;
    let tree = ts_parser
        .parse(source, None)
        .context("tree-sitter parse returned None")?;

    let mut info = TestPresenceInfo::default();
    walk_for_tests(tree.root_node(), source.as_bytes(), false, &mut info);
    info.has_inline_tests = !info.test_modules.is_empty() || !info.test_functions.is_empty();
    Ok(info)
}

fn walk_for_tests(
    node: Node,
    source_bytes: &[u8],
    in_cfg_test_mod: bool,
    info: &mut TestPresenceInfo,
) {
    match node.kind() {
        "mod_item" => {
            let is_cfg_test = item_has_cfg_test(node, source_bytes);
            if is_cfg_test {
                let name = node
                    .child_by_field_name("name")
                    .and_then(|n| n.utf8_text(source_bytes).ok())
                    .unwrap_or_default()
                    .to_string();
                info.test_modules.push(TestModuleSpan {
                    name,
                    start_line: (node.start_position().row + 1) as u32,
                    end_line: (node.end_position().row + 1) as u32,
                });
            }
            let child_flag = in_cfg_test_mod || is_cfg_test;
            if let Some(body) = node.child_by_field_name("body") {
                let mut cur = body.walk();
                for child in body.children(&mut cur) {
                    walk_for_tests(child, source_bytes, child_flag, info);
                }
            }
            return;
        }
        "function_item" => {
            if let Some(attr_name) = item_test_attribute(node, source_bytes) {
                let name = node
                    .child_by_field_name("name")
                    .and_then(|n| n.utf8_text(source_bytes).ok())
                    .unwrap_or_default()
                    .to_string();
                info.test_functions.push(TestFunctionSpan {
                    name,
                    attribute: attr_name,
                    inside_cfg_test_mod: in_cfg_test_mod,
                    start_line: (node.start_position().row + 1) as u32,
                    end_line: (node.end_position().row + 1) as u32,
                });
            }
        }
        _ => {}
    }

    let mut cur = node.walk();
    for child in node.children(&mut cur) {
        walk_for_tests(child, source_bytes, in_cfg_test_mod, info);
    }
}

fn collect_attached_attributes(item: Node) -> Vec<Node> {
    let mut attrs = Vec::new();
    let mut prev = item.prev_sibling();
    while let Some(sib) = prev {
        match sib.kind() {
            "attribute_item" => attrs.push(sib),
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        prev = sib.prev_sibling();
    }
    attrs.reverse();
    attrs
}

fn item_has_cfg_test(mod_node: Node, source_bytes: &[u8]) -> bool {
    for attr_item in collect_attached_attributes(mod_node) {
        let mut cur = attr_item.walk();
        for child in attr_item.named_children(&mut cur) {
            if child.kind() == "attribute"
                && let Some(name_node) = child.named_child(0)
                && name_node.kind() == "identifier"
                && name_node.utf8_text(source_bytes).ok() == Some("cfg")
                && let Some(args) = child.child_by_field_name("arguments")
                && token_tree_enables_test(args, source_bytes)
            {
                return true;
            }
        }
    }
    false
}

fn token_tree_enables_test(tt: Node, source_bytes: &[u8]) -> bool {
    let mut cur = tt.walk();
    let children: Vec<Node> = tt.named_children(&mut cur).collect();
    let mut i = 0;
    while i < children.len() {
        let c = children[i];
        match c.kind() {
            "identifier" => {
                let text = c.utf8_text(source_bytes).unwrap_or("");
                if text == "test" {
                    return true;
                }
                if text == "not" {
                    // Skip negated predicate arguments such as `#[cfg(not(test))]`.
                    i += 1;
                }
            }
            "token_tree" => {
                if token_tree_enables_test(c, source_bytes) {
                    return true;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn item_test_attribute(fn_node: Node, source_bytes: &[u8]) -> Option<String> {
    for attr_item in collect_attached_attributes(fn_node) {
        let mut cur = attr_item.walk();
        for child in attr_item.named_children(&mut cur) {
            if child.kind() == "attribute"
                && let Some(path_node) = child.named_child(0)
            {
                let raw = path_node.utf8_text(source_bytes).unwrap_or("");
                let normalized: String = raw.split_whitespace().collect();
                if matches!(
                    normalized.as_str(),
                    "test" | "tokio::test" | "async_std::test" | "rstest" | "rstest::rstest"
                ) {
                    return Some(normalized);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod test_discovery_tests {
    use super::*;

    #[test]
    fn detects_cfg_test_module_and_recognized_test_attributes() {
        let src = r#"
#[cfg(test)]
mod tests {
    #[test]
    fn sync_case() {}

    #[tokio::test]
    async fn tokio_case() {}

    #[async_std::test]
    async fn async_std_case() {}

    #[rstest]
    fn rstest_case() {}

    mod nested {
        #[tokio::test(flavor = "multi_thread")]
        async fn nested_case() {}
    }
}
"#;
        let info = find_test_items(src).unwrap();
        assert!(info.has_inline_tests);
        assert_eq!(info.test_modules.len(), 1);
        assert_eq!(info.test_modules[0].name, "tests");
        assert_eq!(info.test_functions.len(), 5);

        let attrs: Vec<(&str, &str, bool)> = info
            .test_functions
            .iter()
            .map(|f| (f.name.as_str(), f.attribute.as_str(), f.inside_cfg_test_mod))
            .collect();
        assert_eq!(
            attrs,
            vec![
                ("sync_case", "test", true),
                ("tokio_case", "tokio::test", true),
                ("async_std_case", "async_std::test", true),
                ("rstest_case", "rstest", true),
                ("nested_case", "tokio::test", true),
            ]
        );
    }

    #[test]
    fn ignores_comments_strings_and_non_test_cfg_attributes() {
        let src = r##"
// #[cfg(test)]
/* #[test] */
#[doc = "#[test] fn fake() {}"]
#[cfg(feature = "test")]
mod not_tests {
    fn ordinary() {
        let _s = "#[test] #[tokio::test] #[cfg(test)]";
    }
}

#[cfg(not(test))]
mod prod_only {
    fn helper() {}
}

#[cfg(test_utils)]
mod utils_mod {
    fn util() {}
}
"##;
        let info = find_test_items(src).unwrap();
        assert!(!info.has_inline_tests);
        assert!(info.test_modules.is_empty());
        assert!(info.test_functions.is_empty());
    }

    #[test]
    fn detects_cfg_all_test_and_standalone_test_fn() {
        let src = r#"
#[cfg(all(test, unix))]
mod unix_tests {
    #[test]
    fn inside() {}
}

#[test]
fn top_level_test() {}
"#;
        let info = find_test_items(src).unwrap();
        assert!(info.has_inline_tests);
        assert_eq!(info.test_modules.len(), 1);
        assert_eq!(info.test_modules[0].name, "unix_tests");
        assert_eq!(info.test_functions.len(), 2);
        assert!(info.test_functions[0].inside_cfg_test_mod);
        assert!(!info.test_functions[1].inside_cfg_test_mod);
    }

    #[test]
    fn find_test_items_is_deterministic() {
        let src = r#"
#[cfg(test)]
mod tests {
    #[test]
    fn a() {}
    #[rstest::rstest]
    fn b() {}
}
"#;
        let r1 = find_test_items(src).unwrap();
        let r2 = find_test_items(src).unwrap();
        assert_eq!(r1, r2);
    }
}
