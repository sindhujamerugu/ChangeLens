/// lang_js.rs — Conservative JavaScript/JSX & TypeScript/TSX analyzer
///
/// Uses `tree-sitter-javascript` (0.23) and `tree-sitter-typescript` (0.23)
/// without modifying the frozen R14/R15 Rust analyzer in `src/parser.rs`,
/// `src/graph.rs`, or `src/impact.rs`.
///
/// # Supported extensions
/// - JavaScript / JSX: `.js`, `.jsx`, `.mjs`, `.cjs`
/// - TypeScript: `.ts`, `.mts`, `.cts`
/// - TSX: `.tsx`
///
/// Type declaration files (`.d.ts`, `.d.mts`, `.d.cts`) contain no runtime
/// function bodies and are excluded from production graph construction.
///
/// # Conservative resolution guarantees
/// - Relative ES module specifiers (`./`, `../`) and static `require('./...')`
///   calls are resolved strictly against the committed file set.
/// - External packages (e.g. `react`, `lucide-react`, `node:fs`) remain
///   unresolved with `UnresolvedReason::UnresolvableImport`.
/// - Type-only TS imports/exports (`import type`, `export type`) are ignored
///   for runtime dependency edges.
/// - Re-export cycles are guarded and ambiguous `export *` or duplicate
///   definitions emit `UnresolvedReason::Ambiguous` with sorted candidates.
/// - Local lexical bindings (parameters, `const`/`let`/`var`, nested functions,
///   `for`/`catch` variables) shadow imports and module-level definitions so
///   shadowed calls become `UnresolvedReason::PossibleLocalShadow`.
/// - Only `this.method()` on an enclosing class and calls through unshadowed
///   namespace imports / `require` bindings resolve member expressions; all
///   other receiver calls remain `UnresolvedReason::ReceiverTypeUnknown`.
/// - All collections use `BTreeMap`/`BTreeSet` for deterministic output.
use crate::git;
use crate::graph::{
    FunctionNode, ResolutionMethod, ResolvedEdge, UnresolvedCall, UnresolvedReason,
};
use crate::parser::{CallKind, CrateConfidence, CrateId, FunctionSpan, ImplContext, SymbolId};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use tree_sitter::{Node, Parser};

const JS_TS_EXTS: &[&str] = &[".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];
const DEFAULT_PROJECT_ROOT: &str = "__js_ts__";

// ---------------------------------------------------------------------------
// Grammar selection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JsGrammar {
    JavaScript,
    TypeScript,
    Tsx,
}

fn grammar_for_path(path: &str) -> JsGrammar {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".tsx") {
        JsGrammar::Tsx
    } else if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") {
        JsGrammar::TypeScript
    } else {
        JsGrammar::JavaScript
    }
}

fn new_parser(grammar: JsGrammar) -> Result<Parser> {
    let mut parser = Parser::new();
    match grammar {
        JsGrammar::JavaScript => {
            parser
                .set_language(&tree_sitter_javascript::LANGUAGE.into())
                .context("tree-sitter-javascript grammar ABI mismatch")?;
        }
        JsGrammar::TypeScript => {
            parser
                .set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
                .context("tree-sitter-typescript (TS) grammar ABI mismatch")?;
        }
        JsGrammar::Tsx => {
            parser
                .set_language(&tree_sitter_typescript::LANGUAGE_TSX.into())
                .context("tree-sitter-typescript (TSX) grammar ABI mismatch")?;
        }
    }
    Ok(parser)
}

// ---------------------------------------------------------------------------
// Output bundle merged cleanly into pipeline's GraphBundle
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct JsTsGraphData {
    pub nodes: Vec<FunctionNode>,
    pub edges: Vec<(SymbolId, SymbolId, ResolvedEdge)>,
    pub unresolved_calls: Vec<UnresolvedCall>,
}

// ---------------------------------------------------------------------------
// Internal module representations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct JsFunctionDef {
    id: SymbolId,
    start_line: u32,
    end_line: u32,
    /// Byte span of the function node for AST re-association during body walk.
    start_byte: usize,
    end_byte: usize,
    /// Enclosing class name for `method_definition` nodes.
    class_name: Option<String>,
    /// True if declared at top level (module scope) — eligible for bare calls & exports.
    is_top_level: bool,
}

#[derive(Debug, Clone)]
enum ImportTarget {
    /// `import { remote as local } from 'spec'` or `import local from 'spec'` (`remote = "default"`).
    Named { specifier: String, remote: String },
    /// `import * as local from 'spec'` or `const local = require('spec')`.
    Namespace { specifier: String },
}

#[derive(Debug, Clone)]
struct ReExportNamed {
    specifier: String,
    remote: String,
}

#[derive(Debug, Clone)]
struct ParsedJsModule {
    file: String,
    functions: Vec<JsFunctionDef>,
    /// Top-level free function names -> SymbolIds (may have >1 on duplicate declarations).
    top_level_fns: BTreeMap<String, Vec<SymbolId>>,
    /// Class name -> (method name -> SymbolIds).
    class_methods: BTreeMap<String, BTreeMap<String, Vec<SymbolId>>>,
    /// Class name -> constructor/class symbol if any (used for JSX class components).
    class_symbols: BTreeMap<String, SymbolId>,
    /// Local binding name -> import metadata.
    imports: BTreeMap<String, ImportTarget>,
    /// Exported name -> local binding name (`"default"` for default exports).
    local_exports: BTreeMap<String, Vec<String>>,
    /// Anonymous default export function/arrow (`export default function() {}`).
    default_export_symbol: Option<SymbolId>,
    /// Exported name -> re-export entries from another module specifier.
    re_exports: BTreeMap<String, Vec<ReExportNamed>>,
    /// `export * as ns from './mod'`.
    namespace_re_exports: BTreeMap<String, String>,
    /// `export * from './mod'`.
    star_re_exports: Vec<String>,
    /// Raw extracted call sites with lexical binding snapshots.
    calls: Vec<RawJsCall>,
}

#[derive(Debug, Clone)]
enum JsCallKind {
    Bare,
    JsxComponent,
    ThisMethod,
    Member { object_name: String },
    Complex,
}

#[derive(Debug, Clone)]
struct RawJsCall {
    caller_id: SymbolId,
    caller_class: Option<String>,
    callee_name: String,
    kind: JsCallKind,
    shadowed_name: Option<String>,
    start_line: u32,
    start_col: u32,
    end_line: u32,
    end_col: u32,
}

// ---------------------------------------------------------------------------
// Public API — Phase 1 function extraction
// ---------------------------------------------------------------------------

/// Extract named functions, class methods, and variable-bound arrow/function
/// expressions from JS/JSX/TS/TSX source text (1-based line numbers).
///
/// Tolerates syntax errors without panicking. Anonymous inline callbacks
/// (e.g. `arr.map(() => {})`) are intentionally excluded.
pub fn extract_functions(source: &str, path: &str) -> Result<Vec<FunctionSpan>> {
    let grammar = grammar_for_path(path);
    let mut parser = new_parser(grammar)?;
    let tree = parser
        .parse(source, None)
        .context("tree-sitter JS/TS parse returned None unexpectedly")?;

    let mut out = Vec::new();
    collect_function_spans(tree.root_node(), source.as_bytes(), &mut out);
    Ok(out)
}

fn collect_function_spans(node: Node, src: &[u8], out: &mut Vec<FunctionSpan>) {
    match node.kind() {
        "function_declaration" | "generator_function_declaration" => {
            if let Some(name_node) = node.child_by_field_name("name")
                && let Some(name) = node_text(name_node, src)
            {
                out.push(make_span(name, node));
            } else if is_default_export_child(node) {
                out.push(make_span("default", node));
            }
        }
        "method_definition" => {
            if let Some(name_node) = node.child_by_field_name("name")
                && let Some(name) = node_text(name_node, src)
            {
                out.push(make_span(name, node));
            }
        }
        "variable_declarator" => {
            if let (Some(name_node), Some(val_node)) = (
                node.child_by_field_name("name"),
                node.child_by_field_name("value"),
            ) && name_node.kind() == "identifier"
                && is_function_value(val_node)
                && let Some(name) = node_text(name_node, src)
            {
                out.push(make_span(name, node));
            }
        }
        "export_statement" => {
            // Handle `export default () => {}` / `export default function() {}`
            if has_keyword_child(node, "default")
                && let Some(val) = node.child_by_field_name("value")
                && is_function_value(val)
            {
                let span_name = val
                    .child_by_field_name("name")
                    .and_then(|n| node_text(n, src))
                    .unwrap_or("default");
                // Only emit here for arrow/function_expression; function_declaration is handled on recursion.
                if !matches!(
                    val.kind(),
                    "function_declaration" | "generator_function_declaration"
                ) {
                    out.push(make_span(span_name, val));
                    // Still walk body for nested named declarations.
                    let mut cursor = val.walk();
                    for child in val.named_children(&mut cursor) {
                        collect_function_spans(child, src, out);
                    }
                    return;
                }
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_function_spans(child, src, out);
    }
}

fn make_span(name: &str, node: Node) -> FunctionSpan {
    FunctionSpan {
        name: name.to_string(),
        start_line: node.start_position().row as u32 + 1,
        end_line: node.end_position().row as u32 + 1,
    }
}

// ---------------------------------------------------------------------------
// Public API — Phase 2 JS/TS dependency graph construction
// ---------------------------------------------------------------------------

/// Build the conservative, deterministic JS/JSX/TS/TSX dependency graph for
/// `js_ts_files` strictly from committed Git blobs at `ref_name`.
pub fn build_js_ts_graph(
    repo_path: &Path,
    ref_name: &str,
    js_ts_files: &[String],
) -> Result<JsTsGraphData> {
    if js_ts_files.is_empty() {
        return Ok(JsTsGraphData::default());
    }

    let package_roots =
        git::list_files_named(repo_path, ref_name, "package.json").unwrap_or_default();
    let file_set: BTreeSet<String> = js_ts_files.iter().cloned().collect();

    let mut modules: BTreeMap<String, ParsedJsModule> = BTreeMap::new();
    for file in js_ts_files {
        let source = match git::read_blob(repo_path, ref_name, file) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let crate_id = project_crate_id_for_file(file, &package_roots);
        if let Ok(parsed) = parse_js_module(&source, file, crate_id) {
            modules.insert(file.clone(), parsed);
        }
    }

    let mut nodes: Vec<FunctionNode> = Vec::new();
    let mut edges: Vec<(SymbolId, SymbolId, ResolvedEdge)> = Vec::new();
    let mut unresolved_calls: Vec<UnresolvedCall> = Vec::new();

    for module in modules.values() {
        for f in &module.functions {
            nodes.push(FunctionNode {
                id: f.id.clone(),
                start_line: f.start_line,
                end_line: f.end_line,
                is_local_fn: !f.is_top_level && f.class_name.is_none(),
            });
        }

        for call in &module.calls {
            match resolve_js_call(module, call, &modules, &file_set) {
                JsResolution::Resolved(target, method) => {
                    edges.push((
                        call.caller_id.clone(),
                        target,
                        ResolvedEdge {
                            call_site_file: module.file.clone(),
                            call_site_start_line: call.start_line,
                            call_site_start_col: call.start_col,
                            call_site_end_line: call.end_line,
                            call_site_end_col: call.end_col,
                            resolution_method: method,
                        },
                    ));
                }
                JsResolution::Unresolved(reason, candidates) => {
                    let call_kind = match call.kind {
                        JsCallKind::Bare | JsCallKind::JsxComponent => CallKind::Free,
                        JsCallKind::ThisMethod | JsCallKind::Member { .. } => CallKind::Method,
                        JsCallKind::Complex => CallKind::Complex,
                    };
                    let path_prefix = match &call.kind {
                        JsCallKind::Member { object_name } => vec![object_name.clone()],
                        JsCallKind::ThisMethod => vec!["this".to_string()],
                        _ => Vec::new(),
                    };
                    let mut sorted_cands = candidates;
                    sorted_cands.sort();
                    sorted_cands.dedup();
                    unresolved_calls.push(UnresolvedCall {
                        caller_id: call.caller_id.clone(),
                        call_site_file: module.file.clone(),
                        call_site_start_line: call.start_line,
                        call_site_start_col: call.start_col,
                        call_site_end_line: call.end_line,
                        call_site_end_col: call.end_col,
                        callee_name: call.callee_name.clone(),
                        path_prefix,
                        call_kind,
                        reason,
                        candidates: sorted_cands,
                    });
                }
            }
        }
    }

    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    edges.sort_by(|a, b| {
        (
            &a.0,
            &a.1,
            &a.2.call_site_file,
            a.2.call_site_start_line,
            a.2.call_site_start_col,
        )
            .cmp(&(
                &b.0,
                &b.1,
                &b.2.call_site_file,
                b.2.call_site_start_line,
                b.2.call_site_start_col,
            ))
    });
    unresolved_calls.sort_by(|a, b| {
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

    Ok(JsTsGraphData {
        nodes,
        edges,
        unresolved_calls,
    })
}

/// Assign each JS/TS file to its deepest enclosing `package.json`, or a stable
/// sentinel `__js_ts__` when none exists. Never collides with Rust crate IDs
/// or the `__unowned__` sentinel.
fn project_crate_id_for_file(file: &str, package_roots: &[String]) -> CrateId {
    let mut best: Option<&str> = None;
    for pkg in package_roots {
        let dir = match pkg.rsplit_once('/') {
            Some((d, _)) => d,
            None => "",
        };
        let matches = if dir.is_empty() {
            true
        } else {
            file.starts_with(&format!("{dir}/"))
        };
        if matches {
            match best {
                Some(prev) if pkg.len() <= prev.len() => {}
                _ => best = Some(pkg.as_str()),
            }
        }
    }

    CrateId {
        root_file: best.unwrap_or(DEFAULT_PROJECT_ROOT).to_string(),
        confidence: CrateConfidence::Conventional,
    }
}

fn mod_path_for_file(file: &str) -> Vec<String> {
    let parts: Vec<&str> = file.split('/').collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = parts[..parts.len() - 1]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    if let Some(last) = parts.last() {
        let stem = strip_known_ext(last);
        if stem != "index" {
            out.push(stem.to_string());
        }
    }
    out
}

fn strip_known_ext(name: &str) -> &str {
    for ext in JS_TS_EXTS {
        if let Some(s) = name.strip_suffix(ext) {
            return s;
        }
    }
    name
}

// ---------------------------------------------------------------------------
// Module parsing (imports, exports, functions, calls + lexical shadowing)
// ---------------------------------------------------------------------------

fn parse_js_module(source: &str, file: &str, crate_id: CrateId) -> Result<ParsedJsModule> {
    let grammar = grammar_for_path(file);
    let mut parser = new_parser(grammar)?;
    let tree = parser
        .parse(source, None)
        .context("tree-sitter JS/TS parse returned None unexpectedly")?;
    let src = source.as_bytes();
    let root = tree.root_node();
    let mod_path = mod_path_for_file(file);

    let mut module = ParsedJsModule {
        file: file.to_string(),
        functions: Vec::new(),
        top_level_fns: BTreeMap::new(),
        class_methods: BTreeMap::new(),
        class_symbols: BTreeMap::new(),
        imports: BTreeMap::new(),
        local_exports: BTreeMap::new(),
        default_export_symbol: None,
        re_exports: BTreeMap::new(),
        namespace_re_exports: BTreeMap::new(),
        star_re_exports: Vec::new(),
        calls: Vec::new(),
    };

    let mut def_counts: BTreeMap<(ImplContext, String), u32> = BTreeMap::new();
    let mut make_id = |impl_context: ImplContext, fn_name: String| -> SymbolId {
        let key = (impl_context.clone(), fn_name.clone());
        let idx = *def_counts.get(&key).unwrap_or(&0);
        def_counts.insert(key, idx + 1);
        SymbolId {
            crate_id: crate_id.clone(),
            file: file.to_string(),
            mod_path: mod_path.clone(),
            impl_context,
            fn_name,
            fn_def_index: idx,
        }
    };

    // Pass 1: collect top-level imports, exports, classes, and all function defs.
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        collect_top_level_item(child, src, &mut module, &mut make_id, false);
    }

    // Also collect nested named functions inside function bodies (for Phase 1 parity & isolation).
    // Note: keep them marked `is_top_level = false` so they never leak into module exports or bare calls.
    let top_defs_snapshot = module.functions.clone();
    for _ in &top_defs_snapshot {
        // Walk each top-level function body in Pass 2 below; nested functions are extracted there.
    }

    // Pass 2: walk every discovered function/method body to extract calls with lexical shadowing.
    let mut body_nodes: BTreeMap<(usize, usize), SymbolId> = BTreeMap::new();
    for f in &module.functions {
        body_nodes.insert((f.start_byte, f.end_byte), f.id.clone());
    }
    walk_module_for_calls(root, src, &body_nodes, &mut module, &mut make_id);

    // Deterministic sorting of helper maps.
    for syms in module.top_level_fns.values_mut() {
        syms.sort();
    }
    for class_map in module.class_methods.values_mut() {
        for syms in class_map.values_mut() {
            syms.sort();
        }
    }

    Ok(module)
}

fn collect_top_level_item(
    node: Node,
    src: &[u8],
    module: &mut ParsedJsModule,
    make_id: &mut dyn FnMut(ImplContext, String) -> SymbolId,
    exported_as_named: bool,
) {
    match node.kind() {
        "import_statement" => {
            collect_import_statement(node, src, module);
        }
        "export_statement" => {
            collect_export_statement(node, src, module, make_id);
        }
        "function_declaration" | "generator_function_declaration" => {
            let name = node
                .child_by_field_name("name")
                .and_then(|n| node_text(n, src))
                .map(str::to_string);
            if let Some(name) = name {
                let id = make_id(ImplContext::Free, name.clone());
                module
                    .top_level_fns
                    .entry(name.clone())
                    .or_default()
                    .push(id.clone());
                if exported_as_named {
                    module
                        .local_exports
                        .entry(name.clone())
                        .or_default()
                        .push(name);
                }
                module.functions.push(JsFunctionDef {
                    id,
                    start_line: node.start_position().row as u32 + 1,
                    end_line: node.end_position().row as u32 + 1,
                    start_byte: node.start_byte(),
                    end_byte: node.end_byte(),
                    class_name: None,
                    is_top_level: true,
                });
            } else if is_default_export_child(node) {
                let id = make_id(ImplContext::Free, "default".to_string());
                module.default_export_symbol = Some(id.clone());
                module.functions.push(JsFunctionDef {
                    id,
                    start_line: node.start_position().row as u32 + 1,
                    end_line: node.end_position().row as u32 + 1,
                    start_byte: node.start_byte(),
                    end_byte: node.end_byte(),
                    class_name: None,
                    is_top_level: true,
                });
            }
        }
        "class_declaration" | "abstract_class_declaration" => {
            if let Some(class_name_node) = node.child_by_field_name("name")
                && let Some(class_name) = node_text(class_name_node, src)
            {
                let class_name = class_name.to_string();
                let class_sym = make_id(
                    ImplContext::Inherent(class_name.clone()),
                    class_name.clone(),
                );
                module
                    .class_symbols
                    .insert(class_name.clone(), class_sym.clone());
                if exported_as_named {
                    module
                        .local_exports
                        .entry(class_name.clone())
                        .or_default()
                        .push(class_name.clone());
                }
                if let Some(body) = node.child_by_field_name("body") {
                    collect_class_methods(body, &class_name, src, module, make_id);
                }
            }
        }
        "lexical_declaration" | "variable_declaration" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() != "variable_declarator" {
                    continue;
                }
                let Some(name_node) = child.child_by_field_name("name") else {
                    continue;
                };
                let Some(val_node) = child.child_by_field_name("value") else {
                    continue;
                };

                // Detect static CommonJS require bindings.
                if let Some(spec) = extract_static_require_specifier(val_node, src) {
                    collect_require_binding(name_node, &spec, src, module);
                    continue;
                }

                if name_node.kind() == "identifier"
                    && is_function_value(val_node)
                    && let Some(name) = node_text(name_node, src)
                {
                    let name = name.to_string();
                    let id = make_id(ImplContext::Free, name.clone());
                    module
                        .top_level_fns
                        .entry(name.clone())
                        .or_default()
                        .push(id.clone());
                    if exported_as_named {
                        module
                            .local_exports
                            .entry(name.clone())
                            .or_default()
                            .push(name);
                    }
                    module.functions.push(JsFunctionDef {
                        id,
                        start_line: child.start_position().row as u32 + 1,
                        end_line: child.end_position().row as u32 + 1,
                        start_byte: child.start_byte(),
                        end_byte: child.end_byte(),
                        class_name: None,
                        is_top_level: true,
                    });
                }
            }
        }
        "expression_statement" => {
            // Minimal CommonJS `module.exports = ...` / `exports.foo = bar`.
            if let Some(expr) = node.named_child(0)
                && expr.kind() == "assignment_expression"
            {
                collect_cjs_export(expr, src, module);
            }
        }
        _ => {}
    }
}

fn collect_class_methods(
    body: Node,
    class_name: &str,
    src: &[u8],
    module: &mut ParsedJsModule,
    make_id: &mut dyn FnMut(ImplContext, String) -> SymbolId,
) {
    let mut cursor = body.walk();
    for member in body.named_children(&mut cursor) {
        if member.kind() == "method_definition"
            && let Some(name_node) = member.child_by_field_name("name")
            && let Some(method_name) = node_text(name_node, src)
        {
            let method_name = method_name.to_string();
            let id = make_id(
                ImplContext::Inherent(class_name.to_string()),
                method_name.clone(),
            );
            module
                .class_methods
                .entry(class_name.to_string())
                .or_default()
                .entry(method_name)
                .or_default()
                .push(id.clone());
            module.functions.push(JsFunctionDef {
                id,
                start_line: member.start_position().row as u32 + 1,
                end_line: member.end_position().row as u32 + 1,
                start_byte: member.start_byte(),
                end_byte: member.end_byte(),
                class_name: Some(class_name.to_string()),
                is_top_level: false,
            });
        }
    }
}

fn collect_import_statement(node: Node, src: &[u8], module: &mut ParsedJsModule) {
    // Skip TypeScript `import type ...` declarations (no runtime dependency).
    if has_keyword_child(node, "type") {
        return;
    }
    let Some(source_node) = node.child_by_field_name("source") else {
        return;
    };
    let Some(specifier) = unquote_string_node(source_node, src) else {
        return;
    };

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() != "import_clause" {
            continue;
        }
        let mut cc = child.walk();
        for part in child.named_children(&mut cc) {
            match part.kind() {
                "identifier" => {
                    if let Some(local) = node_text(part, src) {
                        module.imports.insert(
                            local.to_string(),
                            ImportTarget::Named {
                                specifier: specifier.clone(),
                                remote: "default".to_string(),
                            },
                        );
                    }
                }
                "namespace_import" => {
                    let mut nc = part.walk();
                    if let Some(id_node) = part
                        .named_children(&mut nc)
                        .find(|n| n.kind() == "identifier")
                        && let Some(local) = node_text(id_node, src)
                    {
                        module.imports.insert(
                            local.to_string(),
                            ImportTarget::Namespace {
                                specifier: specifier.clone(),
                            },
                        );
                    }
                }
                "named_imports" => {
                    let mut ic = part.walk();
                    for spec_node in part.named_children(&mut ic) {
                        if spec_node.kind() != "import_specifier" {
                            continue;
                        }
                        // Skip individual `import { type Foo, bar } from './mod'` type specifiers.
                        if has_keyword_child(spec_node, "type") {
                            continue;
                        }
                        let Some(name_node) = spec_node.child_by_field_name("name") else {
                            continue;
                        };
                        let Some(remote) = node_text(name_node, src) else {
                            continue;
                        };
                        let local = spec_node
                            .child_by_field_name("alias")
                            .and_then(|a| node_text(a, src))
                            .unwrap_or(remote);
                        module.imports.insert(
                            local.to_string(),
                            ImportTarget::Named {
                                specifier: specifier.clone(),
                                remote: remote.to_string(),
                            },
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

fn collect_export_statement(
    node: Node,
    src: &[u8],
    module: &mut ParsedJsModule,
    make_id: &mut dyn FnMut(ImplContext, String) -> SymbolId,
) {
    // Ignore TypeScript `export type ...`.
    if has_keyword_child(node, "type") {
        return;
    }

    let is_default = has_keyword_child(node, "default");
    let source_spec = node
        .child_by_field_name("source")
        .and_then(|n| unquote_string_node(n, src));

    // Re-exports: `export { a, b as c } from './other'` or `export * from './other'`
    if let Some(specifier) = source_spec {
        if has_token_child(node, "*") {
            // Check `export * as ns from './other'`.
            let mut cursor = node.walk();
            if let Some(ns_node) = node
                .named_children(&mut cursor)
                .find(|n| n.kind() == "namespace_export")
            {
                let mut nc = ns_node.walk();
                if let Some(id_node) = ns_node
                    .named_children(&mut nc)
                    .find(|n| n.kind() == "identifier")
                    && let Some(ns_name) = node_text(id_node, src)
                {
                    module
                        .namespace_re_exports
                        .insert(ns_name.to_string(), specifier);
                }
            } else {
                module.star_re_exports.push(specifier);
            }
            return;
        }

        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() != "export_clause" {
                continue;
            }
            let mut ec = child.walk();
            for spec_node in child.named_children(&mut ec) {
                if spec_node.kind() != "export_specifier" || has_keyword_child(spec_node, "type") {
                    continue;
                }
                let Some(remote) = spec_node
                    .child_by_field_name("name")
                    .and_then(|n| node_text(n, src))
                else {
                    continue;
                };
                let exported = spec_node
                    .child_by_field_name("alias")
                    .and_then(|n| node_text(n, src))
                    .unwrap_or(remote);
                module
                    .re_exports
                    .entry(exported.to_string())
                    .or_default()
                    .push(ReExportNamed {
                        specifier: specifier.clone(),
                        remote: remote.to_string(),
                    });
            }
        }
        return;
    }

    // `export default ...`
    if is_default {
        if let Some(decl) = node.child_by_field_name("declaration") {
            let before_len = module.functions.len();
            collect_top_level_item(decl, src, module, make_id, false);
            if let Some(name_node) = decl.child_by_field_name("name")
                && let Some(name) = node_text(name_node, src)
            {
                module
                    .local_exports
                    .entry("default".to_string())
                    .or_default()
                    .push(name.to_string());
                // Also expose by its declared name in case local refs use it (already in top_level_fns).
            } else if module.functions.len() > before_len {
                module.default_export_symbol = Some(module.functions[before_len].id.clone());
            }
            return;
        }
        if let Some(val) = node.child_by_field_name("value") {
            let unwrapped = unwrap_expr(val);
            if unwrapped.kind() == "identifier" {
                if let Some(name) = node_text(unwrapped, src) {
                    module
                        .local_exports
                        .entry("default".to_string())
                        .or_default()
                        .push(name.to_string());
                }
            } else if is_function_value(unwrapped) {
                let fn_name = unwrapped
                    .child_by_field_name("name")
                    .and_then(|n| node_text(n, src))
                    .unwrap_or("default");
                let id = make_id(ImplContext::Free, fn_name.to_string());
                module.default_export_symbol = Some(id.clone());
                if fn_name != "default" {
                    module
                        .top_level_fns
                        .entry(fn_name.to_string())
                        .or_default()
                        .push(id.clone());
                }
                module.functions.push(JsFunctionDef {
                    id,
                    start_line: unwrapped.start_position().row as u32 + 1,
                    end_line: unwrapped.end_position().row as u32 + 1,
                    start_byte: unwrapped.start_byte(),
                    end_byte: unwrapped.end_byte(),
                    class_name: None,
                    is_top_level: true,
                });
            }
        }
        return;
    }

    // `export function foo() {}` / `export const bar = () => {}` / `export class Baz {}`
    if let Some(decl) = node.child_by_field_name("declaration") {
        collect_top_level_item(decl, src, module, make_id, true);
        return;
    }

    // Local named export list: `export { a, b as c }`
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() != "export_clause" {
            continue;
        }
        let mut ec = child.walk();
        for spec_node in child.named_children(&mut ec) {
            if spec_node.kind() != "export_specifier" || has_keyword_child(spec_node, "type") {
                continue;
            }
            let Some(local) = spec_node
                .child_by_field_name("name")
                .and_then(|n| node_text(n, src))
            else {
                continue;
            };
            let exported = spec_node
                .child_by_field_name("alias")
                .and_then(|n| node_text(n, src))
                .unwrap_or(local);
            module
                .local_exports
                .entry(exported.to_string())
                .or_default()
                .push(local.to_string());
        }
    }
}

fn extract_static_require_specifier(val: Node, src: &[u8]) -> Option<String> {
    let expr = unwrap_expr(val);
    if expr.kind() != "call_expression" {
        return None;
    }
    let callee = expr.child_by_field_name("function")?;
    if node_text(callee, src)? != "require" {
        return None;
    }
    let args = expr.child_by_field_name("arguments")?;
    if args.named_child_count() != 1 {
        return None;
    }
    let arg = args.named_child(0)?;
    unquote_string_node(arg, src)
}

fn collect_require_binding(name_node: Node, spec: &str, src: &[u8], module: &mut ParsedJsModule) {
    match name_node.kind() {
        "identifier" => {
            if let Some(local) = node_text(name_node, src) {
                module.imports.insert(
                    local.to_string(),
                    ImportTarget::Namespace {
                        specifier: spec.to_string(),
                    },
                );
            }
        }
        "object_pattern" => {
            let mut cursor = name_node.walk();
            for prop in name_node.named_children(&mut cursor) {
                match prop.kind() {
                    "shorthand_property_identifier_pattern" => {
                        if let Some(name) = node_text(prop, src) {
                            module.imports.insert(
                                name.to_string(),
                                ImportTarget::Named {
                                    specifier: spec.to_string(),
                                    remote: name.to_string(),
                                },
                            );
                        }
                    }
                    "pair_pattern" => {
                        if let (Some(k), Some(v)) = (
                            prop.child_by_field_name("key"),
                            prop.child_by_field_name("value"),
                        ) && let Some(remote) = node_text(k, src)
                            && v.kind() == "identifier"
                            && let Some(local) = node_text(v, src)
                        {
                            module.imports.insert(
                                local.to_string(),
                                ImportTarget::Named {
                                    specifier: spec.to_string(),
                                    remote: remote.to_string(),
                                },
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn collect_cjs_export(assign: Node, src: &[u8], module: &mut ParsedJsModule) {
    let (Some(left), Some(right)) = (
        assign.child_by_field_name("left"),
        assign.child_by_field_name("right"),
    ) else {
        return;
    };
    let left_text = node_text(left, src).unwrap_or("");
    let right_expr = unwrap_expr(right);

    if left_text == "module.exports" {
        if right_expr.kind() == "identifier"
            && let Some(name) = node_text(right_expr, src)
        {
            module
                .local_exports
                .entry("default".to_string())
                .or_default()
                .push(name.to_string());
        } else if right_expr.kind() == "object" {
            let mut cursor = right_expr.walk();
            for prop in right_expr.named_children(&mut cursor) {
                match prop.kind() {
                    "shorthand_property_identifier" => {
                        if let Some(name) = node_text(prop, src) {
                            module
                                .local_exports
                                .entry(name.to_string())
                                .or_default()
                                .push(name.to_string());
                        }
                    }
                    "pair" => {
                        if let (Some(k), Some(v)) = (
                            prop.child_by_field_name("key"),
                            prop.child_by_field_name("value"),
                        ) && let Some(exported) = node_text(k, src)
                            && v.kind() == "identifier"
                            && let Some(local) = node_text(v, src)
                        {
                            module
                                .local_exports
                                .entry(exported.to_string())
                                .or_default()
                                .push(local.to_string());
                        }
                    }
                    _ => {}
                }
            }
        }
    } else if let Some(exported) = left_text.strip_prefix("exports.")
        && !exported.contains('.')
        && right_expr.kind() == "identifier"
        && let Some(local) = node_text(right_expr, src)
    {
        module
            .local_exports
            .entry(exported.to_string())
            .or_default()
            .push(local.to_string());
    }
}

// ---------------------------------------------------------------------------
// Body walk with lexical scope & shadowing tracking
// ---------------------------------------------------------------------------

struct JsScopeEnv {
    frames: Vec<BTreeSet<String>>,
}

impl JsScopeEnv {
    fn new() -> Self {
        JsScopeEnv {
            frames: vec![BTreeSet::new()],
        }
    }

    fn push(&mut self) {
        self.frames.push(BTreeSet::new());
    }

    fn pop(&mut self) {
        if self.frames.len() > 1 {
            self.frames.pop();
        }
    }

    fn insert(&mut self, name: String) {
        if let Some(top) = self.frames.last_mut() {
            top.insert(name);
        }
    }

    fn is_shadowed(&self, name: &str) -> bool {
        self.frames.iter().any(|f| f.contains(name))
    }
}

fn walk_module_for_calls(
    node: Node,
    src: &[u8],
    body_nodes: &BTreeMap<(usize, usize), SymbolId>,
    module: &mut ParsedJsModule,
    make_id: &mut dyn FnMut(ImplContext, String) -> SymbolId,
) {
    if let Some(sym_id) = body_nodes.get(&(node.start_byte(), node.end_byte())) {
        let caller_class = match &sym_id.impl_context {
            ImplContext::Inherent(cls) => Some(cls.clone()),
            _ => None,
        };
        let fn_node = match node.kind() {
            "variable_declarator" => node
                .child_by_field_name("value")
                .map(unwrap_expr)
                .unwrap_or(node),
            _ => node,
        };
        let mut env = JsScopeEnv::new();
        bind_function_params(fn_node, src, &mut env);
        if let Some(body) = fn_node.child_by_field_name("body") {
            walk_body_calls(
                body,
                src,
                sym_id,
                caller_class.as_deref(),
                &mut env,
                module,
                make_id,
            );
        }
        return;
    }

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        walk_module_for_calls(child, src, body_nodes, module, make_id);
    }
}

fn walk_body_calls(
    node: Node,
    src: &[u8],
    caller_id: &SymbolId,
    caller_class: Option<&str>,
    env: &mut JsScopeEnv,
    module: &mut ParsedJsModule,
    make_id: &mut dyn FnMut(ImplContext, String) -> SymbolId,
) {
    match node.kind() {
        "statement_block" => {
            env.push();
            let mut cursor = node.walk();
            // Pre-hoist nested function declarations inside this block so calls before them see them.
            for child in node.named_children(&mut cursor) {
                if matches!(
                    child.kind(),
                    "function_declaration" | "generator_function_declaration"
                ) && let Some(name_node) = child.child_by_field_name("name")
                    && let Some(name) = node_text(name_node, src)
                {
                    env.insert(name.to_string());
                }
            }
            let mut cursor2 = node.walk();
            for child in node.named_children(&mut cursor2) {
                walk_body_calls(child, src, caller_id, caller_class, env, module, make_id);
            }
            env.pop();
        }
        "lexical_declaration" | "variable_declaration" => {
            let mut cursor = node.walk();
            for decl in node.named_children(&mut cursor) {
                if decl.kind() != "variable_declarator" {
                    continue;
                }
                // Walk initializer BEFORE binding variable name to avoid self-shadowing calls in init.
                if let Some(val) = decl.child_by_field_name("value") {
                    walk_body_calls(val, src, caller_id, caller_class, env, module, make_id);
                }
                if let Some(name_node) = decl.child_by_field_name("name") {
                    bind_pattern_names(name_node, src, env);
                }
            }
        }
        "for_statement" | "for_in_statement" => {
            env.push();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                walk_body_calls(child, src, caller_id, caller_class, env, module, make_id);
            }
            env.pop();
        }
        "catch_clause" => {
            env.push();
            if let Some(param) = node.child_by_field_name("parameter") {
                bind_pattern_names(param, src, env);
            }
            if let Some(body) = node.child_by_field_name("body") {
                walk_body_calls(body, src, caller_id, caller_class, env, module, make_id);
            }
            env.pop();
        }
        "arrow_function" | "function_expression" | "function" | "generator_function" => {
            // Inline callback: keep caller_id as enclosing function for conservative impact,
            // but isolate callback parameters and locals in a fresh frame!
            env.push();
            bind_function_params(node, src, env);
            if let Some(body) = node.child_by_field_name("body") {
                walk_body_calls(body, src, caller_id, caller_class, env, module, make_id);
            }
            env.pop();
        }
        "function_declaration" | "generator_function_declaration" => {
            // Nested named function declaration: bind its name in enclosing frame and walk with isolated frame.
            let nested_name = node
                .child_by_field_name("name")
                .and_then(|n| node_text(n, src))
                .map(str::to_string);
            if let Some(name) = nested_name {
                env.insert(name);
            }
            env.push();
            bind_function_params(node, src, env);
            if let Some(body) = node.child_by_field_name("body") {
                walk_body_calls(body, src, caller_id, caller_class, env, module, make_id);
            }
            env.pop();
        }
        "call_expression" => {
            record_call_expression(node, src, caller_id, caller_class, env, module);
            // Recurse into arguments and chained receiver expressions.
            if let Some(func) = node.child_by_field_name("function") {
                // Avoid double-recording bare identifier itself; recurse into member object or nested calls.
                if func.kind() == "member_expression" {
                    if let Some(obj) = func.child_by_field_name("object") {
                        walk_body_calls(obj, src, caller_id, caller_class, env, module, make_id);
                    }
                } else if func.kind() != "identifier" {
                    walk_body_calls(func, src, caller_id, caller_class, env, module, make_id);
                }
            }
            if let Some(args) = node.child_by_field_name("arguments") {
                walk_body_calls(args, src, caller_id, caller_class, env, module, make_id);
            }
        }
        "jsx_opening_element" | "jsx_self_closing_element" => {
            record_jsx_component(node, src, caller_id, caller_class, env, module);
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() != "identifier" {
                    walk_body_calls(child, src, caller_id, caller_class, env, module, make_id);
                }
            }
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                walk_body_calls(child, src, caller_id, caller_class, env, module, make_id);
            }
        }
    }
}

fn record_call_expression(
    node: Node,
    src: &[u8],
    caller_id: &SymbolId,
    caller_class: Option<&str>,
    env: &JsScopeEnv,
    module: &mut ParsedJsModule,
) {
    let Some(func) = node.child_by_field_name("function") else {
        return;
    };
    let func = unwrap_expr(func);
    let pos = node.start_position();
    let end = node.end_position();

    match func.kind() {
        "identifier" => {
            let Some(name) = node_text(func, src) else {
                return;
            };
            let shadowed_name = if env.is_shadowed(name) {
                Some(name.to_string())
            } else {
                None
            };
            module.calls.push(RawJsCall {
                caller_id: caller_id.clone(),
                caller_class: caller_class.map(str::to_string),
                callee_name: name.to_string(),
                kind: JsCallKind::Bare,
                shadowed_name,
                start_line: pos.row as u32 + 1,
                start_col: pos.column as u32 + 1,
                end_line: end.row as u32 + 1,
                end_col: end.column as u32 + 1,
            });
        }
        "member_expression" => {
            let Some(obj_node) = func.child_by_field_name("object") else {
                return;
            };
            let Some(prop_node) = func.child_by_field_name("property") else {
                return;
            };
            let Some(prop_name) = node_text(prop_node, src) else {
                return;
            };
            let obj_unwrapped = unwrap_expr(obj_node);
            if obj_unwrapped.kind() == "this" {
                module.calls.push(RawJsCall {
                    caller_id: caller_id.clone(),
                    caller_class: caller_class.map(str::to_string),
                    callee_name: prop_name.to_string(),
                    kind: JsCallKind::ThisMethod,
                    shadowed_name: None,
                    start_line: pos.row as u32 + 1,
                    start_col: pos.column as u32 + 1,
                    end_line: end.row as u32 + 1,
                    end_col: end.column as u32 + 1,
                });
            } else if obj_unwrapped.kind() == "identifier"
                && let Some(obj_name) = node_text(obj_unwrapped, src)
            {
                let shadowed_name = if env.is_shadowed(obj_name) {
                    Some(obj_name.to_string())
                } else {
                    None
                };
                module.calls.push(RawJsCall {
                    caller_id: caller_id.clone(),
                    caller_class: caller_class.map(str::to_string),
                    callee_name: prop_name.to_string(),
                    kind: JsCallKind::Member {
                        object_name: obj_name.to_string(),
                    },
                    shadowed_name,
                    start_line: pos.row as u32 + 1,
                    start_col: pos.column as u32 + 1,
                    end_line: end.row as u32 + 1,
                    end_col: end.column as u32 + 1,
                });
            } else {
                module.calls.push(RawJsCall {
                    caller_id: caller_id.clone(),
                    caller_class: caller_class.map(str::to_string),
                    callee_name: prop_name.to_string(),
                    kind: JsCallKind::Member {
                        object_name: String::new(),
                    },
                    shadowed_name: None,
                    start_line: pos.row as u32 + 1,
                    start_col: pos.column as u32 + 1,
                    end_line: end.row as u32 + 1,
                    end_col: end.column as u32 + 1,
                });
            }
        }
        "super" => {}
        _ => {
            module.calls.push(RawJsCall {
                caller_id: caller_id.clone(),
                caller_class: caller_class.map(str::to_string),
                callee_name: "<complex>".to_string(),
                kind: JsCallKind::Complex,
                shadowed_name: None,
                start_line: pos.row as u32 + 1,
                start_col: pos.column as u32 + 1,
                end_line: end.row as u32 + 1,
                end_col: end.column as u32 + 1,
            });
        }
    }
}

fn record_jsx_component(
    node: Node,
    src: &[u8],
    caller_id: &SymbolId,
    caller_class: Option<&str>,
    env: &JsScopeEnv,
    module: &mut ParsedJsModule,
) {
    let Some(name_node) = node.child_by_field_name("name") else {
        return;
    };
    if name_node.kind() != "identifier" {
        return;
    }
    let Some(name) = node_text(name_node, src) else {
        return;
    };
    // Lowercase JSX tags are HTML intrinsics (`<div>`, `<span>`), not component calls.
    if !name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return;
    }
    let pos = name_node.start_position();
    let end = name_node.end_position();
    let shadowed_name = if env.is_shadowed(name) {
        Some(name.to_string())
    } else {
        None
    };
    module.calls.push(RawJsCall {
        caller_id: caller_id.clone(),
        caller_class: caller_class.map(str::to_string),
        callee_name: name.to_string(),
        kind: JsCallKind::JsxComponent,
        shadowed_name,
        start_line: pos.row as u32 + 1,
        start_col: pos.column as u32 + 1,
        end_line: end.row as u32 + 1,
        end_col: end.column as u32 + 1,
    });
}

fn bind_function_params(node: Node, src: &[u8], env: &mut JsScopeEnv) {
    if let Some(params) = node.child_by_field_name("parameters") {
        let mut cursor = params.walk();
        for param in params.named_children(&mut cursor) {
            bind_pattern_names(param, src, env);
        }
    } else if let Some(param) = node.child_by_field_name("parameter") {
        bind_pattern_names(param, src, env);
    }
}

fn bind_pattern_names(node: Node, src: &[u8], env: &mut JsScopeEnv) {
    match node.kind() {
        "identifier" | "shorthand_property_identifier_pattern" => {
            if let Some(name) = node_text(node, src) {
                env.insert(name.to_string());
            }
        }
        "required_parameter" | "optional_parameter" => {
            if let Some(pat) = node.child_by_field_name("pattern") {
                bind_pattern_names(pat, src, env);
            }
        }
        "assignment_pattern" => {
            if let Some(left) = node.child_by_field_name("left") {
                bind_pattern_names(left, src, env);
            }
        }
        "rest_pattern" | "array_pattern" | "object_pattern" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                bind_pattern_names(child, src, env);
            }
        }
        "pair_pattern" => {
            if let Some(val) = node.child_by_field_name("value") {
                bind_pattern_names(val, src, env);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Conservative resolution engine
// ---------------------------------------------------------------------------

enum JsResolution {
    Resolved(SymbolId, ResolutionMethod),
    Unresolved(UnresolvedReason, Vec<SymbolId>),
}

fn resolve_js_call(
    module: &ParsedJsModule,
    call: &RawJsCall,
    modules: &BTreeMap<String, ParsedJsModule>,
    file_set: &BTreeSet<String>,
) -> JsResolution {
    match &call.kind {
        JsCallKind::Complex => {
            JsResolution::Unresolved(UnresolvedReason::ComplexCallee, Vec::new())
        }
        JsCallKind::ThisMethod => {
            let Some(class_name) = call.caller_class.as_deref() else {
                return JsResolution::Unresolved(UnresolvedReason::ReceiverTypeUnknown, Vec::new());
            };
            match module
                .class_methods
                .get(class_name)
                .and_then(|m| m.get(&call.callee_name))
            {
                Some(syms) if syms.len() == 1 => JsResolution::Resolved(
                    syms[0].clone(),
                    ResolutionMethod::SelfMethodOnInherentImpl,
                ),
                Some(syms) if syms.len() > 1 => {
                    JsResolution::Unresolved(UnresolvedReason::Ambiguous, syms.clone())
                }
                _ => JsResolution::Unresolved(UnresolvedReason::ReceiverTypeUnknown, Vec::new()),
            }
        }
        JsCallKind::Member { object_name } => {
            if object_name.is_empty() {
                return JsResolution::Unresolved(UnresolvedReason::ReceiverTypeUnknown, Vec::new());
            }
            if let Some(ImportTarget::Namespace { specifier }) = module.imports.get(object_name) {
                if call.shadowed_name.is_some() {
                    return JsResolution::Unresolved(
                        UnresolvedReason::PossibleLocalShadow,
                        Vec::new(),
                    );
                }
                let Some(target_file) = resolve_module_specifier(&module.file, specifier, file_set)
                else {
                    return JsResolution::Unresolved(
                        UnresolvedReason::UnresolvableImport,
                        Vec::new(),
                    );
                };
                return resolve_export_symbol(&target_file, &call.callee_name, modules, file_set);
            }
            JsResolution::Unresolved(UnresolvedReason::ReceiverTypeUnknown, Vec::new())
        }
        JsCallKind::Bare | JsCallKind::JsxComponent => {
            if call.shadowed_name.is_some() {
                return JsResolution::Unresolved(UnresolvedReason::PossibleLocalShadow, Vec::new());
            }
            // 1. Same-file top-level function / component.
            if let Some(syms) = module.top_level_fns.get(&call.callee_name) {
                return match syms.len() {
                    1 => JsResolution::Resolved(
                        syms[0].clone(),
                        ResolutionMethod::UnambiguousFreeCall,
                    ),
                    _ => JsResolution::Unresolved(UnresolvedReason::Ambiguous, syms.clone()),
                };
            }
            if matches!(call.kind, JsCallKind::JsxComponent)
                && let Some(class_sym) = module.class_symbols.get(&call.callee_name)
            {
                return JsResolution::Resolved(
                    class_sym.clone(),
                    ResolutionMethod::UnambiguousFreeCall,
                );
            }
            // 2. Imported symbol.
            if let Some(import_target) = module.imports.get(&call.callee_name) {
                return match import_target {
                    ImportTarget::Named { specifier, remote } => {
                        let Some(target_file) =
                            resolve_module_specifier(&module.file, specifier, file_set)
                        else {
                            return JsResolution::Unresolved(
                                UnresolvedReason::UnresolvableImport,
                                Vec::new(),
                            );
                        };
                        resolve_export_symbol(&target_file, remote, modules, file_set)
                    }
                    ImportTarget::Namespace { .. } => {
                        JsResolution::Unresolved(UnresolvedReason::UnresolvableImport, Vec::new())
                    }
                };
            }
            JsResolution::Unresolved(UnresolvedReason::NotFound, Vec::new())
        }
    }
}

fn resolve_export_symbol(
    file: &str,
    export_name: &str,
    modules: &BTreeMap<String, ParsedJsModule>,
    file_set: &BTreeSet<String>,
) -> JsResolution {
    let mut visited = BTreeSet::new();
    let candidates = collect_export_candidates(file, export_name, modules, file_set, &mut visited);
    match candidates.len() {
        0 => JsResolution::Unresolved(UnresolvedReason::UnresolvableImport, Vec::new()),
        1 => JsResolution::Resolved(
            candidates.into_iter().next().unwrap(),
            ResolutionMethod::UnambiguousFreeCall,
        ),
        _ => JsResolution::Unresolved(
            UnresolvedReason::Ambiguous,
            candidates.into_iter().collect(),
        ),
    }
}

fn collect_export_candidates(
    file: &str,
    export_name: &str,
    modules: &BTreeMap<String, ParsedJsModule>,
    file_set: &BTreeSet<String>,
    visited: &mut BTreeSet<(String, String)>,
) -> BTreeSet<SymbolId> {
    let mut out = BTreeSet::new();
    if !visited.insert((file.to_string(), export_name.to_string())) {
        return out;
    }
    let Some(module) = modules.get(file) else {
        return out;
    };

    // 1. Direct anonymous default export.
    if export_name == "default"
        && let Some(sym) = &module.default_export_symbol
    {
        out.insert(sym.clone());
    }

    // 2. Local exports (`export function foo`, `export { foo as bar }`, `export default Foo`).
    if let Some(local_names) = module.local_exports.get(export_name) {
        for local_name in local_names {
            if let Some(syms) = module.top_level_fns.get(local_name) {
                for s in syms {
                    out.insert(s.clone());
                }
            }
            if let Some(cs) = module.class_symbols.get(local_name) {
                out.insert(cs.clone());
            }
            // Also follow `import { x } from './a'; export default x;`.
            if let Some(ImportTarget::Named { specifier, remote }) = module.imports.get(local_name)
                && let Some(target_file) = resolve_module_specifier(file, specifier, file_set)
            {
                let nested =
                    collect_export_candidates(&target_file, remote, modules, file_set, visited);
                out.extend(nested);
            }
        }
    }

    // 3. Explicit named re-exports (`export { a as b } from './other'`).
    if let Some(re_list) = module.re_exports.get(export_name) {
        for re in re_list {
            if let Some(target_file) = resolve_module_specifier(file, &re.specifier, file_set) {
                let nested =
                    collect_export_candidates(&target_file, &re.remote, modules, file_set, visited);
                out.extend(nested);
            }
        }
    }

    // 4. `export * from './other'` (never re-exports `default` per ES module spec).
    if export_name != "default" && out.is_empty() {
        for spec in &module.star_re_exports {
            if let Some(target_file) = resolve_module_specifier(file, spec, file_set) {
                let nested = collect_export_candidates(
                    &target_file,
                    export_name,
                    modules,
                    file_set,
                    visited,
                );
                out.extend(nested);
            }
        }
    }

    out
}

/// Deterministically resolve a relative JS/TS module specifier against the
/// committed file set. Bare/external package specifiers return `None`.
pub fn resolve_module_specifier(
    from_file: &str,
    specifier: &str,
    file_set: &BTreeSet<String>,
) -> Option<String> {
    if !specifier.starts_with("./") && !specifier.starts_with("../") {
        return None;
    }

    let base_dir = match from_file.rsplit_once('/') {
        Some((dir, _)) => dir,
        None => "",
    };

    let normalized = normalize_relative_path(base_dir, specifier)?;

    // 1. Exact path match.
    if file_set.contains(&normalized) {
        return Some(normalized);
    }

    // 2. Append known extensions.
    for ext in JS_TS_EXTS {
        let candidate = format!("{normalized}{ext}");
        if file_set.contains(&candidate) {
            return Some(candidate);
        }
    }

    // 3. TS ESM-style `.js`/`.jsx` import pointing to `.ts`/`.tsx` source.
    if let Some(stem) = normalized
        .strip_suffix(".js")
        .or_else(|| normalized.strip_suffix(".mjs"))
        .or_else(|| normalized.strip_suffix(".cjs"))
    {
        for ext in [".ts", ".tsx", ".mts", ".cts"] {
            let candidate = format!("{stem}{ext}");
            if file_set.contains(&candidate) {
                return Some(candidate);
            }
        }
    }
    if let Some(stem) = normalized.strip_suffix(".jsx") {
        let candidate = format!("{stem}.tsx");
        if file_set.contains(&candidate) {
            return Some(candidate);
        }
    }

    // 4. Directory index resolution.
    for ext in JS_TS_EXTS {
        let candidate = format!("{normalized}/index{ext}");
        if file_set.contains(&candidate) {
            return Some(candidate);
        }
    }

    None
}

fn normalize_relative_path(base_dir: &str, specifier: &str) -> Option<String> {
    let mut parts: Vec<&str> = if base_dir.is_empty() {
        Vec::new()
    } else {
        base_dir.split('/').filter(|s| !s.is_empty()).collect()
    };

    for seg in specifier.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

// ---------------------------------------------------------------------------
// AST helpers
// ---------------------------------------------------------------------------

fn node_text<'a>(node: Node, src: &'a [u8]) -> Option<&'a str> {
    node.utf8_text(src).ok()
}

fn unwrap_expr(mut node: Node) -> Node {
    loop {
        match node.kind() {
            "parenthesized_expression" => {
                if let Some(inner) = node.named_child(0) {
                    node = inner;
                } else {
                    break;
                }
            }
            "as_expression" | "satisfies_expression" | "type_assertion" | "non_null_expression" => {
                if let Some(inner) = node.named_child(0) {
                    node = inner;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    node
}

fn is_function_value(node: Node) -> bool {
    let inner = unwrap_expr(node);
    matches!(
        inner.kind(),
        "arrow_function" | "function_expression" | "function" | "generator_function"
    )
}

fn is_default_export_child(node: Node) -> bool {
    node.parent()
        .is_some_and(|p| p.kind() == "export_statement" && has_keyword_child(p, "default"))
}

fn has_keyword_child(node: Node, kw: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor).any(|c| c.kind() == kw)
}

fn has_token_child(node: Node, tok: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor).any(|c| c.kind() == tok)
}

fn unquote_string_node(node: Node, src: &[u8]) -> Option<String> {
    if node.kind() != "string" {
        return None;
    }
    let raw = node_text(node, src)?;
    let trimmed = raw
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')))?;
    Some(trimmed.to_string())
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn init_repo(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        let sig = git2::Signature::now("Test", "test@example.com").unwrap();
        let mut index = repo.index().unwrap();
        for (rel, content) in files {
            let full = dir.path().join(rel);
            if let Some(p) = full.parent() {
                std::fs::create_dir_all(p).unwrap();
            }
            std::fs::write(&full, content).unwrap();
            index.add_path(Path::new(rel)).unwrap();
        }
        let tree_id = index.write_tree().unwrap();
        let tree = repo.find_tree(tree_id).unwrap();
        repo.commit(Some("HEAD"), &sig, &sig, "init", &tree, &[])
            .unwrap();
        dir
    }

    #[test]
    fn extracts_js_jsx_functions_and_ignores_inline_callbacks() {
        let src = r#"
export async function getIncidents(params) {
  return params.map((x) => x + 1);
}
export const DashboardPage = () => {
  const localHelper = function() { return 1; };
  return <div onClick={() => localHelper()}>{localHelper()}</div>;
};
class Service {
  fetchAll() { return []; }
}
export default function () { return null; }
"#;
        let spans = extract_functions(src, "src/DashboardPage.jsx").unwrap();
        let names: Vec<&str> = spans.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"getIncidents"), "{names:?}");
        assert!(names.contains(&"DashboardPage"), "{names:?}");
        assert!(names.contains(&"localHelper"), "{names:?}");
        assert!(names.contains(&"fetchAll"), "{names:?}");
        assert!(names.contains(&"default"), "{names:?}");
        assert_eq!(
            spans.len(),
            5,
            "anonymous callbacks must not be extracted: {names:?}"
        );
    }

    #[test]
    fn extracts_ts_tsx_functions_and_unwraps_assertions() {
        let src = r#"
export function formatLabel<T extends string>(v: T): string {
  return v;
}
export const computeScore = ((n: number): number => n * 2) as (n: number) => number;
export const RiskCard = () => <div>{formatLabel("ok")}</div>;
"#;
        let spans = extract_functions(src, "src/RiskCard.tsx").unwrap();
        let names: Vec<&str> = spans.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["formatLabel", "computeScore", "RiskCard"]);
    }

    #[test]
    fn resolves_named_default_alias_namespace_and_reexports() {
        let dir = init_repo(&[
            ("package.json", "{}"),
            (
                "src/api.js",
                "export async function getIncidents() { return []; }\nexport function helper() { return 1; }\n",
            ),
            (
                "src/barrel.js",
                "export { getIncidents as fetchIncidents } from './api';\nexport * from './api';\n",
            ),
            (
                "src/Badge.jsx",
                "export default function SeverityBadge() { return <span />; }\n",
            ),
            (
                "src/DashboardPage.jsx",
                r#"
import { fetchIncidents } from './barrel';
import * as apiNs from './api';
import Badge from './Badge';
import { Link } from 'react-router-dom';

export function DashboardPage() {
  fetchIncidents();
  apiNs.helper();
  return <div><Badge /><Link /></div>;
}
"#,
            ),
        ]);
        let files = git::list_js_ts_files(dir.path(), "HEAD").unwrap();
        let g = build_js_ts_graph(dir.path(), "HEAD", &files).unwrap();

        let resolved: Vec<(&str, &str, &str, &str)> = g
            .edges
            .iter()
            .map(|(caller, callee, _)| {
                (
                    caller.file.as_str(),
                    caller.fn_name.as_str(),
                    callee.file.as_str(),
                    callee.fn_name.as_str(),
                )
            })
            .collect();

        assert!(
            resolved.contains(&(
                "src/DashboardPage.jsx",
                "DashboardPage",
                "src/api.js",
                "getIncidents"
            )),
            "expected barrel re-export resolution: {resolved:?}"
        );
        assert!(
            resolved.contains(&(
                "src/DashboardPage.jsx",
                "DashboardPage",
                "src/api.js",
                "helper"
            )),
            "expected namespace call resolution: {resolved:?}"
        );
        assert!(
            resolved.contains(&(
                "src/DashboardPage.jsx",
                "DashboardPage",
                "src/Badge.jsx",
                "SeverityBadge"
            )),
            "expected default JSX component resolution: {resolved:?}"
        );
        assert!(
            g.unresolved_calls.iter().any(
                |u| u.callee_name == "Link" && u.reason == UnresolvedReason::UnresolvableImport
            ),
            "external JSX component Link must stay unresolved: {:?}",
            g.unresolved_calls
        );
    }

    #[test]
    fn negative_shadowing_and_type_only_imports_never_fabricate_edges() {
        let dir = init_repo(&[
            ("package.json", "{}"),
            (
                "src/api.ts",
                "export function target() { return 1; }\nexport type MyFn = () => void;\n",
            ),
            (
                "src/consumer.ts",
                r#"
import { target, type MyFn } from './api';
import type { MyFn as OnlyType } from './api';

export function shadowedParam(target: () => void) {
  target();
}
export function shadowedLocal() {
  const target = () => {};
  target();
}
export function unknownReceiver(obj: { target: () => void }) {
  obj.target();
}
export function validCall() {
  target();
}
export function initBeforeShadow() {
  const x = target();
  const target = () => x;
  return target();
}
"#,
            ),
        ]);
        let files = git::list_js_ts_files(dir.path(), "HEAD").unwrap();
        let g = build_js_ts_graph(dir.path(), "HEAD", &files).unwrap();

        let resolved: Vec<(&str, &str)> = g
            .edges
            .iter()
            .map(|(c, t, _)| (c.fn_name.as_str(), t.fn_name.as_str()))
            .collect();

        assert_eq!(
            resolved,
            vec![("initBeforeShadow", "target"), ("validCall", "target")],
            "shadowed and receiver calls must never resolve: {resolved:?}"
        );
        let shadow_count = g
            .unresolved_calls
            .iter()
            .filter(|u| {
                u.callee_name == "target" && u.reason == UnresolvedReason::PossibleLocalShadow
            })
            .count();
        assert_eq!(
            shadow_count, 3,
            "expected 3 shadowed calls: {:?}",
            g.unresolved_calls
        );
        assert!(g.unresolved_calls.iter().any(|u| {
            u.callee_name == "target" && u.reason == UnresolvedReason::ReceiverTypeUnknown
        }));
    }

    #[test]
    fn ambiguous_star_reexports_remain_unresolved() {
        let dir = init_repo(&[
            ("package.json", "{}"),
            ("src/a.js", "export function dup() { return 1; }\n"),
            ("src/b.js", "export function dup() { return 2; }\n"),
            (
                "src/index.js",
                "export * from './a';\nexport * from './b';\n",
            ),
            (
                "src/main.js",
                "import { dup } from './index';\nexport function run() { return dup(); }\n",
            ),
        ]);
        let files = git::list_js_ts_files(dir.path(), "HEAD").unwrap();
        let g = build_js_ts_graph(dir.path(), "HEAD", &files).unwrap();
        assert!(
            g.edges.is_empty(),
            "ambiguous export * must not fabricate edge"
        );
        assert!(g.unresolved_calls.iter().any(|u| {
            u.callee_name == "dup"
                && u.reason == UnresolvedReason::Ambiguous
                && u.candidates.len() == 2
        }));
    }

    #[test]
    fn resolves_ts_esm_js_extension_and_this_method() {
        let dir = init_repo(&[
            ("package.json", "{}"),
            (
                "src/util.ts",
                "export function format(x: string): string { return x; }\n",
            ),
            (
                "src/service.ts",
                r#"
import { format } from './util.js';
export class Worker {
  helper(s: string) { return format(s); }
  run() { return this.helper('ok'); }
}
"#,
            ),
        ]);
        let files = git::list_js_ts_files(dir.path(), "HEAD").unwrap();
        let g = build_js_ts_graph(dir.path(), "HEAD", &files).unwrap();
        assert_eq!(
            g.edges.len(),
            2,
            "expected format + this.helper edges: {:?}",
            g.edges
        );
        assert!(g.edges.iter().any(|(c, t, e)| {
            c.fn_name == "run"
                && t.fn_name == "helper"
                && e.resolution_method == ResolutionMethod::SelfMethodOnInherentImpl
        }));
    }
}
