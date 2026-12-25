/// graph.rs — Conservative, deterministic function dependency graph (Phase 2, Step 2c)
///
/// Implements the frozen R14 architecture (`docs/phase2-architecture-r14.md`):
/// - Crate-root discovery (§3)
/// - File ownership resolution via declaration-graph traversal (§4)
/// - Import classification into function imports vs single-level module aliases (§6.3)
/// - Deterministic node insertion ordered by `SymbolId` (§5.4, §12)
/// - Conservative free-function and `self`-method call resolution (§9, §10)
/// - Explicit `UnresolvedCall` recording with reasons and sorted candidates (§11)
///
/// All internal collections use `BTreeMap`/`BTreeSet` — no `HashMap`/`HashSet`
/// is used in the analysis path.
use crate::git;
use crate::parser::{
    self, CallKind, CrateConfidence, CrateId, FunctionDef, ImplContext, ImportEntry,
    ImportUnresolvableReason, ModuleAliasEntry, ModuleResolutionStatus, ParsedFile, PathAnchor,
    RawCallSite, ScopeId, SymbolId,
};
use anyhow::{Context, Result};
use petgraph::graph::{DiGraph, NodeIndex};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

// ---------------------------------------------------------------------------
// Public data types (R14 §4, §9.2, §11)
// ---------------------------------------------------------------------------

/// A crate's claim over a file and the logical module path it assigns to it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CrateOwnership {
    pub crate_id: CrateId,
    pub logical_mod_path: Vec<String>,
}

/// Resolved ownership of a `.rs` file within the repository snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOwnership {
    /// Reachable from exactly one discovered crate root.
    OwnedBy(CrateOwnership),
    /// Reachable from multiple crates. Cross-file calls involving this file
    /// are recorded as `SharedFileOwnership`; within-file free calls resolve
    /// separately per crate context.
    SharedBy(Vec<CrateOwnership>),
    /// Not reachable from any discovered crate root.
    Unowned,
}

/// Diagnostic produced during declaration-graph traversal (§4.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleDiagnostic {
    pub crate_id: CrateId,
    pub declaring_file: String,
    pub declared_name: String,
    pub candidate_paths: [String; 2],
    pub status: ModuleResolutionStatus,
}

/// Context passed into call resolution (§9.2).
#[derive(Debug, Clone)]
pub struct ResolutionContext<'a> {
    pub crate_id: &'a CrateId,
    pub file: &'a str,
    pub file_ownership: &'a FileOwnership,
    pub calling_mod_path: &'a [String],
}

/// Node payload stored in `FunctionGraph` (§11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionNode {
    pub id: SymbolId,
    pub start_line: u32,
    pub end_line: u32,
    pub is_local_fn: bool,
}

/// Directed edge payload representing a verified caller → callee call site (§11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedEdge {
    pub call_site_file: String,
    pub call_site_start_line: u32,
    pub call_site_start_col: u32,
    pub call_site_end_line: u32,
    pub call_site_end_col: u32,
    pub resolution_method: ResolutionMethod,
}

/// Rule that produced a `ResolvedEdge` (§11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionMethod {
    UnambiguousFreeCall,
    SelfMethodOnInherentImpl,
}

/// Call site that could not be conservatively resolved to a unique edge (§11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedCall {
    pub caller_id: SymbolId,
    pub call_site_file: String,
    pub call_site_start_line: u32,
    pub call_site_start_col: u32,
    pub call_site_end_line: u32,
    pub call_site_end_col: u32,
    pub callee_name: String,
    pub path_prefix: Vec<String>,
    pub call_kind: CallKind,
    pub reason: UnresolvedReason,
    pub candidates: Vec<SymbolId>,
}

/// Reason a call site remained unresolved (§11).
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)] // Full R14 enum variant set; several variants are emitted by diagnostics/later steps.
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

/// Directed caller → callee dependency graph (§11).
pub type FunctionGraph = DiGraph<FunctionNode, ResolvedEdge>;

/// Complete output of `build_graph` (§11).
#[derive(Debug)]
pub struct GraphBundle {
    pub graph: FunctionGraph,
    pub node_lookup: BTreeMap<SymbolId, NodeIndex>,
    pub unresolved_calls: Vec<UnresolvedCall>,
    pub snapshot_ref: String,
}

// ---------------------------------------------------------------------------
// Step 2: Crate-root discovery (R14 §3.2)
// ---------------------------------------------------------------------------

/// Discover Rust crate roots from a sorted slice of repo-relative `.rs` paths.
///
/// Follows the R14 §3.2 depth table where depth is the number of non-empty
/// directory segments before the final `src/` component.
pub fn discover_crate_roots(rs_files: &[String]) -> Vec<CrateId> {
    let mut roots: BTreeSet<CrateId> = BTreeSet::new();

    for path in rs_files {
        let parts: Vec<&str> = path.split('/').collect();
        // Find the final `src` component.
        let Some(src_idx) = parts.iter().rposition(|&c| c == "src") else {
            continue;
        };
        let tail = &parts[src_idx + 1..];
        let depth = parts[..src_idx].iter().filter(|c| !c.is_empty()).count();

        let is_lib_or_main = tail.len() == 1 && matches!(tail[0], "lib.rs" | "main.rs");
        let is_bin_root = tail.len() == 2 && tail[0] == "bin" && tail[1].ends_with(".rs");

        if is_lib_or_main {
            let confidence = if depth <= 2 {
                CrateConfidence::Conventional
            } else {
                CrateConfidence::Heuristic
            };
            roots.insert(CrateId {
                root_file: path.clone(),
                confidence,
            });
        } else if is_bin_root && depth <= 1 {
            roots.insert(CrateId {
                root_file: path.clone(),
                confidence: CrateConfidence::Conventional,
            });
        }
    }

    roots.into_iter().collect()
}

/// Compute the module root directory (with trailing `/`) for a crate root file.
fn root_dir_for_crate(crate_id: &CrateId) -> String {
    match crate_id.root_file.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/"),
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Step 3: Declaration-graph traversal and file ownership (R14 §2.5, §4.3)
// ---------------------------------------------------------------------------

/// Traverse out-of-line `mod name;` declarations from each discovered crate root
/// in sorted order and classify every `.rs` file as `OwnedBy`, `SharedBy`, or
/// `Unowned`.
pub fn resolve_module_ownership(
    repo_path: &Path,
    ref_name: &str,
    rs_files: &[String],
    crate_roots: &[CrateId],
) -> Result<(BTreeMap<String, FileOwnership>, Vec<ModuleDiagnostic>)> {
    let file_set: BTreeSet<&str> = rs_files.iter().map(String::as_str).collect();
    let mut ownership: BTreeMap<String, FileOwnership> = rs_files
        .iter()
        .map(|f| (f.clone(), FileOwnership::Unowned))
        .collect();
    let mut diagnostics: Vec<ModuleDiagnostic> = Vec::new();

    // Process crate roots in deterministic sorted order.
    let mut sorted_roots: Vec<CrateId> = crate_roots.to_vec();
    sorted_roots.sort();

    for crate_id in &sorted_roots {
        let root_dir = root_dir_for_crate(crate_id);
        let mut seen_by_crate: BTreeSet<String> = BTreeSet::new();
        // Queue: (file_path, logical_mod_path). Always pop smallest path first.
        let mut queue: BTreeMap<String, Vec<String>> = BTreeMap::new();
        queue.insert(crate_id.root_file.clone(), Vec::new());

        while let Some((file_path, logical_mod_path)) = queue.pop_first() {
            if !seen_by_crate.insert(file_path.clone()) {
                // DuplicateClaim within the same crate — do not re-enqueue.
                continue;
            }

            let claim = CrateOwnership {
                crate_id: crate_id.clone(),
                logical_mod_path: logical_mod_path.clone(),
            };
            record_ownership_claim(&mut ownership, &file_path, claim);

            let source = git::read_blob(repo_path, ref_name, &file_path)
                .with_context(|| format!("Failed to read '{file_path}' at '{ref_name}'"))?;
            let parsed = parser::parse_file_full(
                &source,
                &file_path,
                crate_id.clone(),
                logical_mod_path,
                &root_dir,
            )
            .with_context(|| format!("Failed to parse module declarations in '{file_path}'"))?;

            for decl in parsed.mod_declarations {
                let status = resolve_mod_declaration(&decl, &file_set);
                match &status {
                    ModuleResolutionStatus::Resolved(target_path) => {
                        if !seen_by_crate.contains(target_path) {
                            queue
                                .entry(target_path.clone())
                                .or_insert(decl.declared_mod_path);
                        }
                    }
                    ModuleResolutionStatus::FileNotFound
                    | ModuleResolutionStatus::AmbiguousModuleFile
                    | ModuleResolutionStatus::UnsupportedPathAttribute => {
                        diagnostics.push(ModuleDiagnostic {
                            crate_id: crate_id.clone(),
                            declaring_file: decl.declaring_file,
                            declared_name: decl.declared_name,
                            candidate_paths: decl.candidate_paths,
                            status,
                        });
                    }
                }
            }
        }
    }

    // Ensure SharedBy entries are deterministically ordered by CrateOwnership.
    for state in ownership.values_mut() {
        if let FileOwnership::SharedBy(claims) = state {
            claims.sort();
        }
    }

    Ok((ownership, diagnostics))
}

fn record_ownership_claim(
    ownership: &mut BTreeMap<String, FileOwnership>,
    file_path: &str,
    claim: CrateOwnership,
) {
    let entry = ownership
        .entry(file_path.to_string())
        .or_insert(FileOwnership::Unowned);
    match entry {
        FileOwnership::Unowned => {
            *entry = FileOwnership::OwnedBy(claim);
        }
        FileOwnership::OwnedBy(existing) => {
            if existing.crate_id != claim.crate_id {
                let mut claims = vec![existing.clone(), claim];
                claims.sort();
                *entry = FileOwnership::SharedBy(claims);
            }
        }
        FileOwnership::SharedBy(claims) => {
            if !claims.iter().any(|c| c.crate_id == claim.crate_id) {
                claims.push(claim);
                claims.sort();
            }
        }
    }
}

fn resolve_mod_declaration(
    decl: &parser::ModDeclaration,
    file_set: &BTreeSet<&str>,
) -> ModuleResolutionStatus {
    if decl.has_path_attribute {
        return ModuleResolutionStatus::UnsupportedPathAttribute;
    }
    let has_file = file_set.contains(decl.candidate_paths[0].as_str());
    let has_mod_rs = file_set.contains(decl.candidate_paths[1].as_str());
    match (has_file, has_mod_rs) {
        (true, false) => ModuleResolutionStatus::Resolved(decl.candidate_paths[0].clone()),
        (false, true) => ModuleResolutionStatus::Resolved(decl.candidate_paths[1].clone()),
        (true, true) => ModuleResolutionStatus::AmbiguousModuleFile,
        (false, false) => ModuleResolutionStatus::FileNotFound,
    }
}

// ---------------------------------------------------------------------------
// Internal parse unit for Steps 5–7
// ---------------------------------------------------------------------------

struct ParsedUnit {
    crate_id: CrateId,
    file: String,
    file_ownership: FileOwnership,
    parsed: ParsedFile,
    /// Map from `fn_def_index` to its enclosing module's `ScopeId` (for rule lookups).
    fn_scope_lookup: BTreeMap<u32, ScopeId>,
}

/// Build the complete conservative, deterministic dependency graph for a Git ref
/// (R14 §12 Steps 1–9).
pub fn build_graph(repo_path: &Path, ref_name: &str) -> Result<GraphBundle> {
    // Step 1: Enumerate eligible committed `.rs` files (sorted).
    let rs_files = git::list_rs_files(repo_path, ref_name)
        .with_context(|| format!("Failed to list Rust files at '{ref_name}'"))?;

    // Step 2: Discover crate roots (sorted).
    let crate_roots = discover_crate_roots(&rs_files);

    // Step 3: Resolve file ownership via declaration-graph traversal.
    let (ownership_map, _diagnostics) =
        resolve_module_ownership(repo_path, ref_name, &rs_files, &crate_roots)?;

    // Steps 4 & 5: Parse every eligible file in every applicable crate context
    // using its finalized logical module path.
    let mut units: Vec<ParsedUnit> = Vec::new();
    for file_path in &rs_files {
        let source = git::read_blob(repo_path, ref_name, file_path)
            .with_context(|| format!("Failed to read '{file_path}' at '{ref_name}'"))?;
        let file_ownership = ownership_map
            .get(file_path)
            .cloned()
            .unwrap_or(FileOwnership::Unowned);

        let contexts: Vec<(CrateId, Vec<String>, String)> = match &file_ownership {
            FileOwnership::OwnedBy(co) => vec![(
                co.crate_id.clone(),
                co.logical_mod_path.clone(),
                root_dir_for_crate(&co.crate_id),
            )],
            FileOwnership::SharedBy(claims) => {
                let mut sorted = claims.clone();
                sorted.sort();
                sorted
                    .into_iter()
                    .map(|co| {
                        let rd = root_dir_for_crate(&co.crate_id);
                        (co.crate_id, co.logical_mod_path, rd)
                    })
                    .collect()
            }
            FileOwnership::Unowned => vec![(CrateId::unowned(), Vec::new(), String::new())],
        };

        for (crate_id, logical_mod_path, root_dir) in contexts {
            let parsed = parser::parse_file_full(
                &source,
                file_path,
                crate_id.clone(),
                logical_mod_path,
                &root_dir,
            )
            .with_context(|| format!("Failed to parse '{file_path}' for graph construction"))?;

            let fn_scope_lookup = build_fn_scope_lookup(&parsed);
            units.push(ParsedUnit {
                crate_id,
                file: file_path.clone(),
                file_ownership: file_ownership.clone(),
                parsed,
                fn_scope_lookup,
            });
        }
    }

    // Build lookup indexes over finalized non-local symbols and known modules.
    let symbol_index = SymbolIndex::from_units(&units);
    let known_modules = collect_known_modules(&units);

    // Step 5b: Classify imports in each scope using finalized symbols & modules (§6.3).
    for unit in &mut units {
        classify_scope_imports(
            &mut unit.parsed.scopes,
            &unit.crate_id,
            &unit.file,
            &unit.file_ownership,
            &symbol_index,
            &known_modules,
        );
    }

    // Step 6: Insert all FunctionDefs (including is_local_fn) sorted by SymbolId.
    let mut all_defs: Vec<&FunctionDef> = units
        .iter()
        .flat_map(|u| u.parsed.function_defs.iter())
        .collect();
    all_defs.sort_by(|a, b| a.id.cmp(&b.id));

    let mut graph: FunctionGraph = DiGraph::new();
    let mut node_lookup: BTreeMap<SymbolId, NodeIndex> = BTreeMap::new();
    for def in all_defs {
        let idx = graph.add_node(FunctionNode {
            id: def.id.clone(),
            start_line: def.start_line,
            end_line: def.end_line,
            is_local_fn: def.is_local_fn,
        });
        node_lookup.insert(def.id.clone(), idx);
    }

    // Step 7: Resolve calls in deterministic order and populate edges / unresolved_calls.
    let mut unresolved_calls: Vec<UnresolvedCall> = Vec::new();
    for unit in &units {
        resolve_unit_calls(
            unit,
            &symbol_index,
            &known_modules,
            &ownership_map,
            &node_lookup,
            &mut graph,
            &mut unresolved_calls,
        );
    }

    // Step 8: Deterministic sorting of unresolved calls (§12 Step 8).
    unresolved_calls.sort_by(|a, b| {
        (
            &a.caller_id,
            a.call_site_start_line,
            a.call_site_start_col,
            a.call_site_end_line,
            a.call_site_end_col,
            &a.callee_name,
        )
            .cmp(&(
                &b.caller_id,
                b.call_site_start_line,
                b.call_site_start_col,
                b.call_site_end_line,
                b.call_site_end_col,
                &b.callee_name,
            ))
    });

    // Step 9: Return GraphBundle.
    Ok(GraphBundle {
        graph,
        node_lookup,
        unresolved_calls,
        snapshot_ref: ref_name.to_string(),
    })
}

/// Map each `FunctionDef.id.fn_def_index` to its module scope by matching `mod_path`.
fn build_fn_scope_lookup(parsed: &ParsedFile) -> BTreeMap<u32, ScopeId> {
    let mut path_to_scope: BTreeMap<Vec<String>, ScopeId> = BTreeMap::new();
    for (&scope_id, scope) in &parsed.scopes {
        path_to_scope
            .entry(scope.module_mod_path.clone())
            .or_insert(scope_id);
    }
    let mut map = BTreeMap::new();
    for def in &parsed.function_defs {
        let scope_id = path_to_scope
            .get(&def.id.mod_path)
            .copied()
            .unwrap_or(parsed.root_scope_id);
        map.insert(def.id.fn_def_index, scope_id);
    }
    map
}

// ---------------------------------------------------------------------------
// Candidate index & known modules (R14 §5.6)
// ---------------------------------------------------------------------------

/// Keyed index of non-local (`is_local_fn == false`) function definitions for
/// deterministic candidate collection.
struct SymbolIndex {
    /// Free functions: `(crate_id, mod_path, fn_name)` → sorted `Vec<SymbolId>`.
    free_fns: BTreeMap<(CrateId, Vec<String>, String), Vec<SymbolId>>,
    /// Inherent methods: `(crate_id, mod_path, type_repr, fn_name)` → sorted `Vec<SymbolId>`.
    inherent_methods: BTreeMap<(CrateId, Vec<String>, String, String), Vec<SymbolId>>,
}

impl SymbolIndex {
    fn from_units(units: &[ParsedUnit]) -> Self {
        let mut free_fns: BTreeMap<(CrateId, Vec<String>, String), Vec<SymbolId>> = BTreeMap::new();
        let mut inherent_methods: BTreeMap<(CrateId, Vec<String>, String, String), Vec<SymbolId>> =
            BTreeMap::new();

        for unit in units {
            for def in &unit.parsed.function_defs {
                if def.is_local_fn {
                    // R14 §5.3 & §5.6: nested local functions are never candidates.
                    continue;
                }
                match &def.id.impl_context {
                    ImplContext::Free => {
                        free_fns
                            .entry((
                                def.id.crate_id.clone(),
                                def.id.mod_path.clone(),
                                def.id.fn_name.clone(),
                            ))
                            .or_default()
                            .push(def.id.clone());
                    }
                    ImplContext::Inherent(type_repr) => {
                        inherent_methods
                            .entry((
                                def.id.crate_id.clone(),
                                def.id.mod_path.clone(),
                                type_repr.clone(),
                                def.id.fn_name.clone(),
                            ))
                            .or_default()
                            .push(def.id.clone());
                    }
                    ImplContext::TraitImpl { .. } => {
                        // Trait impl methods are not eligible targets for Phase 2 resolution.
                    }
                }
            }
        }

        for list in free_fns.values_mut() {
            list.sort();
        }
        for list in inherent_methods.values_mut() {
            list.sort();
        }

        SymbolIndex {
            free_fns,
            inherent_methods,
        }
    }

    fn collect_free(
        &self,
        crate_id: &CrateId,
        mod_path: &[String],
        fn_name: &str,
        same_file_only: Option<&str>,
    ) -> Vec<SymbolId> {
        let key = (crate_id.clone(), mod_path.to_vec(), fn_name.to_string());
        self.free_fns
            .get(&key)
            .map(|ids| {
                ids.iter()
                    .filter(|id| same_file_only.is_none_or(|f| id.file == f))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn collect_inherent(
        &self,
        crate_id: &CrateId,
        mod_path: &[String],
        type_repr: &str,
        method_name: &str,
        same_file_only: Option<&str>,
    ) -> Vec<SymbolId> {
        let key = (
            crate_id.clone(),
            mod_path.to_vec(),
            type_repr.to_string(),
            method_name.to_string(),
        );
        self.inherent_methods
            .get(&key)
            .map(|ids| {
                ids.iter()
                    .filter(|id| same_file_only.is_none_or(|f| id.file == f))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// For each crate, collect the set of logical module paths belonging to it
/// (both file-backed and inline `mod` scopes).
fn collect_known_modules(units: &[ParsedUnit]) -> BTreeMap<CrateId, BTreeSet<Vec<String>>> {
    let mut map: BTreeMap<CrateId, BTreeSet<Vec<String>>> = BTreeMap::new();
    for unit in units {
        if unit.crate_id.is_unowned_sentinel() {
            continue;
        }
        let mods = map.entry(unit.crate_id.clone()).or_default();
        for scope in unit.parsed.scopes.values() {
            mods.insert(scope.module_mod_path.clone());
        }
    }
    map
}

// ---------------------------------------------------------------------------
// Step 5b: Import classification (R14 §6.3)
// ---------------------------------------------------------------------------

fn classify_scope_imports(
    scopes: &mut BTreeMap<ScopeId, parser::Scope>,
    crate_id: &CrateId,
    file_path: &str,
    file_ownership: &FileOwnership,
    symbol_index: &SymbolIndex,
    known_modules: &BTreeMap<CrateId, BTreeSet<Vec<String>>>,
) {
    let same_file_only = match file_ownership {
        FileOwnership::OwnedBy(co) if co.crate_id.confidence == CrateConfidence::Conventional => {
            None
        }
        _ => Some(file_path),
    };
    let crate_mods = known_modules.get(crate_id);

    for (&scope_id, scope) in scopes.iter_mut() {
        let mut updated_imports: Vec<ImportEntry> = Vec::new();
        let mut new_aliases: Vec<ModuleAliasEntry> = Vec::new();

        for entry in std::mem::take(&mut scope.imports) {
            if entry.unresolvable_reason.is_some() {
                updated_imports.push(entry);
                continue;
            }

            let is_aliased = entry.local_name != entry.item_name;
            let mut full_mod_path = entry.module_path.clone();
            full_mod_path.push(entry.item_name.clone());

            let is_fn = !symbol_index
                .collect_free(
                    crate_id,
                    &entry.module_path,
                    &entry.item_name,
                    same_file_only,
                )
                .is_empty();
            let is_mod = !crate_id.is_unowned_sentinel()
                && crate_mods.is_some_and(|mods| mods.contains(&full_mod_path));

            match (is_aliased, is_fn, is_mod) {
                // Forms A & B: explicit alias `use ...::target as alias`.
                (true, true, false) => {
                    updated_imports.push(entry);
                }
                (true, false, true) => {
                    new_aliases.push(ModuleAliasEntry {
                        local_alias: entry.local_name,
                        canonical_mod_path: full_mod_path,
                        scope_id,
                    });
                }
                (true, true, true) | (true, false, false) => {
                    updated_imports.push(ImportEntry {
                        unresolvable_reason: Some(
                            ImportUnresolvableReason::AmbiguousImportClassification,
                        ),
                        ..entry
                    });
                }
                // Form C: unaliased import `use ...::b`.
                (false, true, false) => {
                    updated_imports.push(entry);
                }
                (false, false, true) => {
                    new_aliases.push(ModuleAliasEntry {
                        local_alias: entry.local_name,
                        canonical_mod_path: full_mod_path,
                        scope_id,
                    });
                }
                (false, true, true) => {
                    // Conservative dual recording: `b::...` sees the module alias;
                    // bare `b()` sees `AmbiguousImportClassification`.
                    new_aliases.push(ModuleAliasEntry {
                        local_alias: entry.local_name.clone(),
                        canonical_mod_path: full_mod_path,
                        scope_id,
                    });
                    updated_imports.push(ImportEntry {
                        unresolvable_reason: Some(
                            ImportUnresolvableReason::AmbiguousImportClassification,
                        ),
                        ..entry
                    });
                }
                (false, false, false) => {
                    updated_imports.push(ImportEntry {
                        unresolvable_reason: Some(ImportUnresolvableReason::UnknownPathAnchor),
                        ..entry
                    });
                }
            }
        }

        scope.imports = updated_imports;
        scope.module_aliases = new_aliases;
    }
}

// ---------------------------------------------------------------------------
// Step 7: Call resolution (R14 §9, §10)
// ---------------------------------------------------------------------------

fn resolve_unit_calls(
    unit: &ParsedUnit,
    symbol_index: &SymbolIndex,
    known_modules: &BTreeMap<CrateId, BTreeSet<Vec<String>>>,
    ownership_map: &BTreeMap<String, FileOwnership>,
    node_lookup: &BTreeMap<SymbolId, NodeIndex>,
    graph: &mut FunctionGraph,
    unresolved_calls: &mut Vec<UnresolvedCall>,
) {
    // Sort function defs by (start_line, start_col proxy = fn_def_index) for deterministic matching.
    let mut fn_defs: Vec<&FunctionDef> = unit.parsed.function_defs.iter().collect();
    fn_defs.sort_by_key(|d| (d.start_line, d.id.fn_def_index));

    // Sort call sites by source location.
    let mut calls: Vec<&RawCallSite> = unit.parsed.raw_call_sites.iter().collect();
    calls.sort_by_key(|c| (c.start_line, c.start_col, c.end_line, c.end_col));

    for call in calls {
        // Assign call to the innermost enclosing function definition (handles nested local fns).
        let Some(caller_def) = find_enclosing_fn(&fn_defs, call.start_line) else {
            continue;
        };

        let scope_id = unit
            .fn_scope_lookup
            .get(&caller_def.id.fn_def_index)
            .copied()
            .unwrap_or(call.scope_id);
        let scope = unit.parsed.scopes.get(&scope_id);

        let ctx = ResolutionContext {
            crate_id: &unit.crate_id,
            file: &unit.file,
            file_ownership: &unit.file_ownership,
            calling_mod_path: &caller_def.id.mod_path,
        };

        match resolve_single_call(
            caller_def,
            call,
            scope,
            &ctx,
            symbol_index,
            known_modules,
            ownership_map,
        ) {
            CallOutcome::Resolved(callee_id, method) => {
                if let (Some(&caller_idx), Some(&callee_idx)) =
                    (node_lookup.get(&caller_def.id), node_lookup.get(&callee_id))
                {
                    graph.add_edge(
                        caller_idx,
                        callee_idx,
                        ResolvedEdge {
                            call_site_file: unit.file.clone(),
                            call_site_start_line: call.start_line,
                            call_site_start_col: call.start_col,
                            call_site_end_line: call.end_line,
                            call_site_end_col: call.end_col,
                            resolution_method: method,
                        },
                    );
                }
            }
            CallOutcome::Unresolved(reason, mut candidates) => {
                candidates.sort();
                unresolved_calls.push(UnresolvedCall {
                    caller_id: caller_def.id.clone(),
                    call_site_file: unit.file.clone(),
                    call_site_start_line: call.start_line,
                    call_site_start_col: call.start_col,
                    call_site_end_line: call.end_line,
                    call_site_end_col: call.end_col,
                    callee_name: call.callee_name.clone(),
                    path_prefix: call.path_prefix.clone(),
                    call_kind: call.call_kind.clone(),
                    reason,
                    candidates,
                });
            }
        }
    }
}

/// Select the innermost `FunctionDef` whose line span contains `line`.
/// Smallest span (`end_line - start_line`) wins; ties prefer nested local
/// functions and then highest `fn_def_index`.
fn find_enclosing_fn<'a>(defs: &[&'a FunctionDef], line: u32) -> Option<&'a FunctionDef> {
    defs.iter()
        .copied()
        .filter(|d| d.start_line <= line && line <= d.end_line)
        .min_by_key(|d| {
            (
                d.end_line.saturating_sub(d.start_line),
                std::cmp::Reverse(d.is_local_fn),
                std::cmp::Reverse(d.id.fn_def_index),
            )
        })
}

enum CallOutcome {
    Resolved(SymbolId, ResolutionMethod),
    Unresolved(UnresolvedReason, Vec<SymbolId>),
}

fn resolve_single_call(
    caller: &FunctionDef,
    call: &RawCallSite,
    scope: Option<&parser::Scope>,
    ctx: &ResolutionContext<'_>,
    symbol_index: &SymbolIndex,
    known_modules: &BTreeMap<CrateId, BTreeSet<Vec<String>>>,
    ownership_map: &BTreeMap<String, FileOwnership>,
) -> CallOutcome {
    // Rule 0.1: closures are never resolved (applies to all call kinds).
    if call.inside_closure {
        return CallOutcome::Unresolved(UnresolvedReason::InsideClosure, Vec::new());
    }

    match call.call_kind {
        CallKind::Complex => CallOutcome::Unresolved(UnresolvedReason::ComplexCallee, Vec::new()),
        CallKind::Method => resolve_method_call(caller, call, ctx, symbol_index, ownership_map),
        CallKind::Free => resolve_free_call(
            caller,
            call,
            scope,
            ctx,
            symbol_index,
            known_modules,
            ownership_map,
        ),
    }
}

/// Resolve a `Free` call following R14 §9.1 (Rule 0) and §9.3 (Rules 1–3).
fn resolve_free_call(
    caller: &FunctionDef,
    call: &RawCallSite,
    scope: Option<&parser::Scope>,
    ctx: &ResolutionContext<'_>,
    symbol_index: &SymbolIndex,
    known_modules: &BTreeMap<CrateId, BTreeSet<Vec<String>>>,
    ownership_map: &BTreeMap<String, FileOwnership>,
) -> CallOutcome {
    let body = &caller.body_analysis;

    // Rule 0.2–0.5 (R15 lexical binding-scope amendment to R14 §9.1).
    if body.has_function_body_use {
        return CallOutcome::Unresolved(UnresolvedReason::FunctionBodyImport, Vec::new());
    }
    if body.has_unsupported_params || call.binding_state.in_unsupported_binding_scope {
        return CallOutcome::Unresolved(UnresolvedReason::UnsupportedBindingForm, Vec::new());
    }
    if call.binding_state.shadowed_by_local {
        return CallOutcome::Unresolved(UnresolvedReason::PossibleLocalShadow, Vec::new());
    }

    match &call.path_anchor {
        PathAnchor::None => {
            // Rule 2: Module-scoped import lookup (no parent-scope walk).
            if let Some(sc) = scope {
                let matching_imports: Vec<&ImportEntry> = sc
                    .imports
                    .iter()
                    .filter(|e| e.local_name == call.callee_name && e.item_name != "*")
                    .collect();

                if matching_imports.len() > 1 {
                    return CallOutcome::Unresolved(UnresolvedReason::DuplicateAlias, Vec::new());
                }
                if let Some(entry) = matching_imports.first() {
                    return match &entry.unresolvable_reason {
                        Some(ImportUnresolvableReason::AmbiguousImportClassification) => {
                            CallOutcome::Unresolved(
                                UnresolvedReason::AmbiguousImportClassification,
                                Vec::new(),
                            )
                        }
                        Some(_) => CallOutcome::Unresolved(
                            UnresolvedReason::UnresolvableImport,
                            Vec::new(),
                        ),
                        None => resolve_free_in_module(
                            ctx,
                            &entry.module_path,
                            &entry.item_name,
                            symbol_index,
                            ownership_map,
                            false,
                        ),
                    };
                }
            }

            // Rule 3: Same-module bare call.
            let same_file_only = rule3_file_filter(ctx);
            let candidates = symbol_index.collect_free(
                ctx.crate_id,
                ctx.calling_mod_path,
                &call.callee_name,
                same_file_only,
            );
            if candidates.is_empty() {
                // If this scope contains a glob import, a missing local definition
                // may have come from that glob — report UnresolvableImport conservatively.
                let has_glob = scope.is_some_and(|sc| {
                    sc.imports.iter().any(|e| {
                        e.unresolvable_reason == Some(ImportUnresolvableReason::GlobImport)
                    })
                });
                if has_glob {
                    return CallOutcome::Unresolved(
                        UnresolvedReason::UnresolvableImport,
                        Vec::new(),
                    );
                }
            }
            finalize_free_candidates(ctx, candidates, ownership_map)
        }
        PathAnchor::Crate => resolve_free_in_module(
            ctx,
            &call.path_prefix,
            &call.callee_name,
            symbol_index,
            ownership_map,
            true,
        ),
        PathAnchor::SelfMod => {
            let mut mod_path = ctx.calling_mod_path.to_vec();
            mod_path.extend(call.path_prefix.iter().cloned());
            resolve_free_in_module(
                ctx,
                &mod_path,
                &call.callee_name,
                symbol_index,
                ownership_map,
                true,
            )
        }
        PathAnchor::Super(n) => {
            let n = *n as usize;
            if n > ctx.calling_mod_path.len() {
                return CallOutcome::Unresolved(UnresolvedReason::InvalidSuperPath, Vec::new());
            }
            let mut mod_path = ctx.calling_mod_path[..ctx.calling_mod_path.len() - n].to_vec();
            mod_path.extend(call.path_prefix.iter().cloned());
            resolve_free_in_module(
                ctx,
                &mod_path,
                &call.callee_name,
                symbol_index,
                ownership_map,
                true,
            )
        }
        PathAnchor::LocalMod => {
            let mut mod_path = ctx.calling_mod_path.to_vec();
            if let Some(first) = call.path_prefix.first() {
                mod_path.push(first.clone());
            }
            resolve_free_in_module(
                ctx,
                &mod_path,
                &call.callee_name,
                symbol_index,
                ownership_map,
                true,
            )
        }
        PathAnchor::ModuleAlias => {
            resolve_via_module_alias(call, scope, ctx, symbol_index, ownership_map)
        }
        PathAnchor::Unknown => {
            // Check if the first segment is a locally declared child module or a module alias.
            if let Some(first) = call.path_prefix.first() {
                if let Some(sc) = scope
                    && sc.module_aliases.iter().any(|a| a.local_alias == *first)
                {
                    return resolve_via_module_alias(call, scope, ctx, symbol_index, ownership_map);
                }

                let mut candidate_mod = ctx.calling_mod_path.to_vec();
                candidate_mod.push(first.clone());
                let is_local_child = call.path_prefix.len() == 1
                    && !ctx.crate_id.is_unowned_sentinel()
                    && known_modules
                        .get(ctx.crate_id)
                        .is_some_and(|mods| mods.contains(&candidate_mod));
                if is_local_child {
                    return resolve_free_in_module(
                        ctx,
                        &candidate_mod,
                        &call.callee_name,
                        symbol_index,
                        ownership_map,
                        true,
                    );
                }
            }

            CallOutcome::Unresolved(UnresolvedReason::UnanchoredQualifiedPath, Vec::new())
        }
    }
}

fn resolve_via_module_alias(
    call: &RawCallSite,
    scope: Option<&parser::Scope>,
    ctx: &ResolutionContext<'_>,
    symbol_index: &SymbolIndex,
    ownership_map: &BTreeMap<String, FileOwnership>,
) -> CallOutcome {
    let Some(first) = call.path_prefix.first() else {
        return CallOutcome::Unresolved(UnresolvedReason::NotFound, Vec::new());
    };
    let Some(sc) = scope else {
        return CallOutcome::Unresolved(UnresolvedReason::NotFound, Vec::new());
    };
    let matches: Vec<&ModuleAliasEntry> = sc
        .module_aliases
        .iter()
        .filter(|a| a.local_alias == *first)
        .collect();
    match matches.len() {
        0 => CallOutcome::Unresolved(UnresolvedReason::NotFound, Vec::new()),
        1 => {
            if call.path_prefix.len() > 1 {
                return CallOutcome::Unresolved(UnresolvedReason::AliasPathTooComplex, Vec::new());
            }
            resolve_free_in_module(
                ctx,
                &matches[0].canonical_mod_path,
                &call.callee_name,
                symbol_index,
                ownership_map,
                true,
            )
        }
        _ => CallOutcome::Unresolved(UnresolvedReason::DuplicateAlias, Vec::new()),
    }
}

fn rule3_file_filter<'a>(ctx: &ResolutionContext<'a>) -> Option<&'a str> {
    match ctx.file_ownership {
        FileOwnership::OwnedBy(co) if co.crate_id.confidence == CrateConfidence::Conventional => {
            None
        }
        // Heuristic roots, SharedBy, and Unowned files are restricted to same file.
        _ => Some(ctx.file),
    }
}

/// Resolve a free function in an explicit module path `target_mod_path`.
/// Enforces §4.2 cross-file ownership guards.
fn resolve_free_in_module(
    ctx: &ResolutionContext<'_>,
    target_mod_path: &[String],
    fn_name: &str,
    symbol_index: &SymbolIndex,
    ownership_map: &BTreeMap<String, FileOwnership>,
    qualified: bool,
) -> CallOutcome {
    // Reject cross-file / unverified callers up front when not Conventional OwnedBy.
    let same_file_only = match ctx.file_ownership {
        FileOwnership::OwnedBy(co) if co.crate_id.confidence == CrateConfidence::Conventional => {
            None
        }
        FileOwnership::OwnedBy(_) => {
            // Heuristic root: never produce cross-file edges; if target mod differs, report HeuristicCrateRoot.
            if qualified && target_mod_path != ctx.calling_mod_path {
                return CallOutcome::Unresolved(UnresolvedReason::HeuristicCrateRoot, Vec::new());
            }
            Some(ctx.file)
        }
        FileOwnership::SharedBy(_) => {
            if qualified && target_mod_path != ctx.calling_mod_path {
                return CallOutcome::Unresolved(UnresolvedReason::SharedFileOwnership, Vec::new());
            }
            Some(ctx.file)
        }
        FileOwnership::Unowned => {
            if qualified {
                return CallOutcome::Unresolved(
                    UnresolvedReason::UnverifiedModuleOwnership,
                    Vec::new(),
                );
            }
            Some(ctx.file)
        }
    };

    let candidates =
        symbol_index.collect_free(ctx.crate_id, target_mod_path, fn_name, same_file_only);
    finalize_free_candidates(ctx, candidates, ownership_map)
}

fn finalize_free_candidates(
    ctx: &ResolutionContext<'_>,
    candidates: Vec<SymbolId>,
    ownership_map: &BTreeMap<String, FileOwnership>,
) -> CallOutcome {
    match candidates.len() {
        0 => CallOutcome::Unresolved(UnresolvedReason::NotFound, Vec::new()),
        1 => {
            let target = &candidates[0];
            if target.file != ctx.file
                && matches!(
                    ownership_map.get(&target.file),
                    Some(FileOwnership::SharedBy(_))
                )
            {
                return CallOutcome::Unresolved(UnresolvedReason::SharedFileOwnership, candidates);
            }
            CallOutcome::Resolved(candidates[0].clone(), ResolutionMethod::UnambiguousFreeCall)
        }
        _ => CallOutcome::Unresolved(UnresolvedReason::Ambiguous, candidates),
    }
}

/// Resolve a `Method` call following R14 §10.
fn resolve_method_call(
    caller: &FunctionDef,
    call: &RawCallSite,
    ctx: &ResolutionContext<'_>,
    symbol_index: &SymbolIndex,
    ownership_map: &BTreeMap<String, FileOwnership>,
) -> CallOutcome {
    // Condition 1: receiver must be exact `self`.
    if !call.receiver_is_self {
        return CallOutcome::Unresolved(UnresolvedReason::ReceiverTypeUnknown, Vec::new());
    }

    // Condition 2: caller must be inside an inherent impl block.
    let ImplContext::Inherent(type_repr) = &caller.id.impl_context else {
        return CallOutcome::Unresolved(UnresolvedReason::ReceiverTypeUnknown, Vec::new());
    };

    // Condition 3: file must be OwnedBy a Conventional crate.
    match ctx.file_ownership {
        FileOwnership::OwnedBy(co) if co.crate_id.confidence == CrateConfidence::Conventional => {}
        FileOwnership::SharedBy(_) => {
            return CallOutcome::Unresolved(UnresolvedReason::SharedFileOwnership, Vec::new());
        }
        FileOwnership::Unowned | FileOwnership::OwnedBy(_) => {
            return CallOutcome::Unresolved(
                UnresolvedReason::UnverifiedModuleOwnership,
                Vec::new(),
            );
        }
    }

    // Conditions 4 & 5: exact same crate, mod_path, Inherent(T), non-local method name.
    let candidates = symbol_index.collect_inherent(
        ctx.crate_id,
        ctx.calling_mod_path,
        type_repr,
        &call.callee_name,
        None,
    );

    match candidates.len() {
        0 => CallOutcome::Unresolved(UnresolvedReason::NotFound, Vec::new()),
        1 => {
            let target = &candidates[0];
            if target.file != ctx.file
                && matches!(
                    ownership_map.get(&target.file),
                    Some(FileOwnership::SharedBy(_))
                )
            {
                return CallOutcome::Unresolved(UnresolvedReason::SharedFileOwnership, candidates);
            }
            CallOutcome::Resolved(
                candidates[0].clone(),
                ResolutionMethod::SelfMethodOnInherentImpl,
            )
        }
        _ => CallOutcome::Unresolved(UnresolvedReason::Ambiguous, candidates),
    }
}

// ---------------------------------------------------------------------------
// Tests (R14 §18: G1–G13, R1–R10, M1–M8, GI1–GI23 + targeted regressions)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use petgraph::visit::EdgeRef;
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

        fn build(&self) -> GraphBundle {
            build_graph(self.path(), "HEAD").expect("build_graph failed")
        }
    }

    fn nodes_named<'a>(bundle: &'a GraphBundle, name: &str) -> Vec<&'a FunctionNode> {
        bundle
            .graph
            .node_weights()
            .filter(|n| n.id.fn_name == name)
            .collect()
    }

    fn has_edge(bundle: &GraphBundle, caller: &SymbolId, callee: &SymbolId) -> bool {
        let Some(&ci) = bundle.node_lookup.get(caller) else {
            return false;
        };
        let Some(&ti) = bundle.node_lookup.get(callee) else {
            return false;
        };
        bundle.graph.edges_connecting(ci, ti).next().is_some()
    }

    fn edges_between<'a>(
        bundle: &'a GraphBundle,
        caller: &SymbolId,
        callee: &SymbolId,
    ) -> Vec<&'a ResolvedEdge> {
        let ci = bundle.node_lookup[caller];
        let ti = bundle.node_lookup[callee];
        bundle
            .graph
            .edges_connecting(ci, ti)
            .map(|e| e.weight())
            .collect()
    }

    fn unresolved_for<'a>(bundle: &'a GraphBundle, callee: &str) -> Vec<&'a UnresolvedCall> {
        bundle
            .unresolved_calls
            .iter()
            .filter(|u| u.callee_name == callee)
            .collect()
    }

    // -----------------------------------------------------------------------
    // G1–G13: Node identity
    // -----------------------------------------------------------------------

    #[test]
    fn g1_same_name_different_files() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "mod a; mod b;\n");
        r.write("src/a.rs", "fn process() {}\n");
        r.write("src/b.rs", "fn process() {}\n");
        r.commit("init");
        let b = r.build();
        assert_eq!(nodes_named(&b, "process").len(), 2);
    }

    #[test]
    fn g2_same_name_different_mods() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod x { fn foo() {} }\nmod y { fn foo() {} }\n",
        );
        r.commit("init");
        let b = r.build();
        assert_eq!(nodes_named(&b, "foo").len(), 2);
    }

    #[test]
    fn g3_generic_inherent_distinct() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct Container<T>(T);\nimpl Container<u32> { fn process(&self) {} }\nimpl Container<String> { fn process(&self) {} }\n",
        );
        r.commit("init");
        let b = r.build();
        assert_eq!(nodes_named(&b, "process").len(), 2);
    }

    #[test]
    fn g4_two_trait_impls_distinct() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "use std::fmt;\nstruct Foo;\nimpl fmt::Display for Foo { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"\") } }\nimpl fmt::Debug for Foo { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"\") } }\n",
        );
        r.commit("init");
        let b = r.build();
        let fmts = nodes_named(&b, "fmt");
        assert_eq!(fmts.len(), 2);
        assert_ne!(fmts[0].id.fn_def_index, fmts[1].id.fn_def_index);
    }

    #[test]
    fn g5_inherent_vs_trait_distinct() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "use std::fmt;\nstruct Foo;\nimpl Foo { fn fmt(&self) {} }\nimpl fmt::Display for Foo { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, \"\") } }\n",
        );
        r.commit("init");
        let b = r.build();
        let fmts = nodes_named(&b, "fmt");
        assert_eq!(fmts.len(), 2);
        assert_ne!(fmts[0].id.impl_context, fmts[1].id.impl_context);
    }

    #[test]
    fn g6_same_method_different_types() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct A;\nstruct B;\nimpl A { fn save(&self) {} }\nimpl B { fn save(&self) {} }\n",
        );
        r.commit("init");
        let b = r.build();
        assert_eq!(nodes_named(&b, "save").len(), 2);
    }

    #[test]
    fn g7_graph_stable_across_runs() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "mod b; mod a;\nfn root() {}\n");
        r.write("src/a.rs", "pub fn alpha() {}\n");
        r.write("src/b.rs", "pub fn beta() { crate::a::alpha(); }\n");
        r.commit("init");

        let b1 = r.build();
        let b2 = r.build();
        let pairs1: Vec<_> = b1.node_lookup.iter().collect();
        let pairs2: Vec<_> = b2.node_lookup.iter().collect();
        assert_eq!(pairs1, pairs2);
        assert_eq!(b1.unresolved_calls, b2.unresolved_calls);
        assert_eq!(b1.graph.edge_count(), b2.graph.edge_count());
    }

    #[test]
    fn g8_working_tree_independent() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn a() { b(); }\nfn b() {}\n");
        let sha = r.commit("init");

        // Dirty working tree after commit.
        std::fs::write(r.path().join("src/lib.rs"), "fn dirty() {}\n").unwrap();

        let b = build_graph(r.path(), &sha).unwrap();
        assert_eq!(nodes_named(&b, "a").len(), 1);
        assert_eq!(nodes_named(&b, "b").len(), 1);
        assert_eq!(nodes_named(&b, "dirty").len(), 0);
        assert_eq!(b.graph.edge_count(), 1);
    }

    #[test]
    fn g9_two_crate_roots_distinct() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "pub fn process() {}\nfn call_lib() { process(); }\n",
        );
        r.write("src/main.rs", "fn process() {}\nfn main() { process(); }\n");
        r.commit("init");
        let b = r.build();
        let procs = nodes_named(&b, "process");
        assert_eq!(procs.len(), 2);
        assert_ne!(procs[0].id.crate_id, procs[1].id.crate_id);
        let call_lib = &nodes_named(&b, "call_lib")[0].id;
        let main_fn = &nodes_named(&b, "main")[0].id;
        let lib_proc = &procs.iter().find(|n| n.id.file == "src/lib.rs").unwrap().id;
        let main_proc = &procs
            .iter()
            .find(|n| n.id.file == "src/main.rs")
            .unwrap()
            .id;
        assert!(has_edge(&b, call_lib, lib_proc));
        assert!(!has_edge(&b, call_lib, main_proc));
        assert!(has_edge(&b, main_fn, main_proc));
        assert!(!has_edge(&b, main_fn, lib_proc));
    }

    #[test]
    fn g10_heuristic_root_no_cross_edges() {
        let r = TestRepo::new();
        r.write(
            "a/b/c/src/lib.rs",
            "mod sub;\nfn root() { crate::sub::helper(); }\n",
        );
        r.write("a/b/c/src/sub.rs", "pub fn helper() {}\n");
        r.commit("init");
        let b = r.build();
        let root = &nodes_named(&b, "root")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;
        assert_eq!(root.crate_id.confidence, CrateConfidence::Heuristic);
        assert!(!has_edge(&b, root, helper));
        assert_eq!(b.graph.edge_count(), 0);
        let u = unresolved_for(&b, "helper");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::HeuristicCrateRoot);
    }

    #[test]
    fn g11_duplicate_free_fn_produces_ambiguous() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn process() {}\nfn process() {}\nfn caller() { process(); }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "process");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::Ambiguous);
        assert_eq!(u[0].candidates.len(), 2);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn g12_duplicate_method_produces_ambiguous() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct Foo;\nimpl Foo {\n    fn save(&self) {}\n    fn save(&self) {}\n    fn run(&self) { self.save(); }\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "save");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::Ambiguous);
        assert_eq!(u[0].candidates.len(), 2);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn g13_unowned_file_has_unowned_crate_id() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "pub fn lib_fn() {}\n");
        r.write("src/unused.rs", "fn orphan() {}\n");
        r.commit("init");
        let b = r.build();
        let orphan = &nodes_named(&b, "orphan")[0].id;
        assert_eq!(orphan.crate_id, CrateId::unowned());
        assert!(orphan.mod_path.is_empty());
    }

    // -----------------------------------------------------------------------
    // R1–R10: Free-function resolution
    // -----------------------------------------------------------------------

    #[test]
    fn r1_same_module_resolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn helper() {}\nfn caller() {\n    helper();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let caller = &nodes_named(&b, "caller")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;
        let edges = edges_between(&b, caller, helper);
        assert_eq!(edges.len(), 1);
        assert_eq!(
            edges[0].resolution_method,
            ResolutionMethod::UnambiguousFreeCall
        );
        assert_eq!(edges[0].call_site_file, "src/lib.rs");
        assert_eq!(edges[0].call_site_start_line, 3);
        assert_eq!(edges[0].call_site_start_col, 5);
    }

    #[test]
    fn r2_ambiguous_free_call_two_distinct_nodes() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "mod a; mod a;\n");
        r.write("src/a.rs", "fn helper() {}\nfn caller() { helper(); }\n");
        r.write("src/a/mod.rs", "fn helper() {}\n");
        r.commit("init");
        // Both src/a.rs and src/a/mod.rs exist -> AmbiguousModuleFile -> Unowned,
        // so use duplicate free fns in same module via inline mod + file test instead.
        let r2 = TestRepo::new();
        r2.write(
            "src/lib.rs",
            "mod m { fn helper() {} }\nmod m { fn helper() {} fn caller() { helper(); } }\n",
        );
        r2.commit("init");
        let b = r2.build();
        let u = unresolved_for(&b, "helper");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::Ambiguous);
        assert_eq!(u[0].candidates.len(), 2);
        assert_ne!(u[0].candidates[0], u[0].candidates[1]);
        // Also ensure first repo reports AmbiguousModuleFile without panicking.
        let files = git::list_rs_files(r.path(), "HEAD").unwrap();
        let roots = discover_crate_roots(&files);
        let (_, diags) = resolve_module_ownership(r.path(), "HEAD", &files, &roots).unwrap();
        assert!(
            diags
                .iter()
                .any(|d| d.status == ModuleResolutionStatus::AmbiguousModuleFile)
        );
    }

    #[test]
    fn r3_crate_anchored_resolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod util;\nfn caller() { crate::util::helper(); }\n",
        );
        r.write("src/util.rs", "pub fn helper() {}\n");
        r.commit("init");
        let b = r.build();
        let caller = &nodes_named(&b, "caller")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;
        assert!(has_edge(&b, caller, helper));
    }

    #[test]
    fn r4_self_anchored_resolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod inner { fn foo() {} fn run() { self::foo(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let foo = &nodes_named(&b, "foo")[0].id;
        assert!(has_edge(&b, run, foo));
    }

    #[test]
    fn r5_super_anchored_resolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn foo() {}\nmod child { fn run() { super::foo(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let foo = &nodes_named(&b, "foo")[0].id;
        assert!(has_edge(&b, run, foo));
    }

    #[test]
    fn r6_import_renamed_resolves_to_original() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod a { pub fn foo() {} }\nuse crate::a::foo as run;\nfn caller() { run(); }\n",
        );
        r.commit("init");
        let b = r.build();
        let caller = &nodes_named(&b, "caller")[0].id;
        let foo = &nodes_named(&b, "foo")[0].id;
        assert_eq!(foo.mod_path, vec!["a".to_string()]);
        assert!(has_edge(&b, caller, foo));
    }

    #[test]
    fn r7_glob_unresolvable() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod a { pub fn foo() {} }\nuse crate::a::*;\nfn caller() { foo(); }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "foo");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::UnresolvableImport);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn r8_unrelated_module_not_resolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod a { fn foo() {} }\nmod b { fn caller() { foo(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "foo");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::NotFound);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn r9_unanchored_path_unresolved() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn caller() { a::b::foo(); }\n");
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "foo");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::UnanchoredQualifiedPath);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn r10_closure_call_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn foo() {}\nfn caller() { let _g = || { foo(); }; }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "foo");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::InsideClosure);
        assert_eq!(b.graph.edge_count(), 0);
    }

    // -----------------------------------------------------------------------
    // M1–M8: Method resolution
    // -----------------------------------------------------------------------

    #[test]
    fn m1_self_method_resolved_inherent() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct Foo;\nimpl Foo {\n    fn a(&self) {\n        self.b();\n    }\n    fn b(&self) {}\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let a = &nodes_named(&b, "a")[0].id;
        let target = &nodes_named(&b, "b")[0].id;
        let edges = edges_between(&b, a, target);
        assert_eq!(edges.len(), 1);
        assert_eq!(
            edges[0].resolution_method,
            ResolutionMethod::SelfMethodOnInherentImpl
        );
    }

    #[test]
    fn m2_non_self_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct Svc;\nimpl Svc { fn save(&self) {} }\nfn run(svc: &Svc) { svc.save(); }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "save");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::ReceiverTypeUnknown);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn m3_self_in_trait_impl_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "use std::fmt;\nstruct Foo;\nimpl Foo { fn helper(&self) {} }\nimpl fmt::Display for Foo { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.helper(); write!(f, \"\") } }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "helper");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::ReceiverTypeUnknown);
    }

    #[test]
    fn m4_chained_self_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct Inner;\nimpl Inner { fn method(&self) {} }\nstruct Outer { inner: Inner }\nimpl Outer { fn run(&self) { self.inner.method(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "method");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::ReceiverTypeUnknown);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn m5_same_name_different_modules_no_cross() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod db {\n    struct Service;\n    impl Service {\n        fn run(&self) { self.save(); }\n        fn save(&self) {}\n    }\n}\nmod log {\n    struct Service;\n    impl Service {\n        fn save(&self) {}\n    }\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let db_save = &nodes_named(&b, "save")
            .into_iter()
            .find(|n| n.id.mod_path == vec!["db".to_string()])
            .unwrap()
            .id;
        let log_save = &nodes_named(&b, "save")
            .into_iter()
            .find(|n| n.id.mod_path == vec!["log".to_string()])
            .unwrap()
            .id;
        assert!(has_edge(&b, run, db_save));
        assert!(!has_edge(&b, run, log_save));
    }

    #[test]
    fn m6_self_method_notfound() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct Foo;\nimpl Foo { fn run(&self) { self.nonexistent(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "nonexistent");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::NotFound);
    }

    #[test]
    fn m7_self_method_in_shared_file() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "mod shared;\n");
        r.write("src/main.rs", "mod shared;\nfn main() {}\n");
        r.write(
            "src/shared.rs",
            "struct S;\nimpl S { fn a(&self) { self.b(); } fn b(&self) {} }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "b");
        assert!(!u.is_empty());
        assert!(
            u.iter()
                .all(|c| c.reason == UnresolvedReason::SharedFileOwnership)
        );
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn m8_duplicate_method_in_impl_produces_ambiguous() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "struct Foo;\nimpl Foo { fn save(&self) {} fn save(&self) {} fn run(&self) { self.save(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "save");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::Ambiguous);
        assert_eq!(u[0].candidates.len(), 2);
    }

    // -----------------------------------------------------------------------
    // GI1–GI23: Integration tests (GI15 is Step 2d/2e; replaced by local-fn test)
    // -----------------------------------------------------------------------

    #[test]
    fn gi1_lib_and_main_separate_crates() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "pub fn process() {}\n");
        r.write("src/main.rs", "fn process() {}\nfn main() {}\n");
        r.commit("init");
        let b = r.build();
        let procs = nodes_named(&b, "process");
        assert_eq!(procs.len(), 2);
        assert_ne!(procs[0].id.crate_id, procs[1].id.crate_id);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn gi2_workspace_two_packages_no_cross() {
        let r = TestRepo::new();
        r.write(
            "crates/alpha/src/lib.rs",
            "pub fn compute() {}\nfn a() { compute(); }\n",
        );
        r.write(
            "crates/beta/src/lib.rs",
            "pub fn compute() {}\nfn b() { compute(); }\n",
        );
        r.commit("init");
        let b = r.build();
        let a = &nodes_named(&b, "a")[0].id;
        let b_fn = &nodes_named(&b, "b")[0].id;
        let computes = nodes_named(&b, "compute");
        assert_eq!(computes.len(), 2);
        let c_alpha = &computes
            .iter()
            .find(|n| n.id.file.contains("alpha"))
            .unwrap()
            .id;
        let c_beta = &computes
            .iter()
            .find(|n| n.id.file.contains("beta"))
            .unwrap()
            .id;
        assert!(has_edge(&b, a, c_alpha));
        assert!(!has_edge(&b, a, c_beta));
        assert!(has_edge(&b, b_fn, c_beta));
        assert!(!has_edge(&b, b_fn, c_alpha));
    }

    #[test]
    fn gi3_import_renamed_resolves_to_original() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod util;\nuse crate::util::helper as h;\nfn run() { h(); }\n",
        );
        r.write("src/util.rs", "pub fn helper() {}\n");
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;
        assert_eq!(helper.mod_path, vec!["util".to_string()]);
        assert!(has_edge(&b, run, helper));
    }

    #[test]
    fn gi4_nested_mod_import_scopes_isolated() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod x { pub fn foo() {} }\nmod y { pub fn foo() {} }\nmod a { use crate::x::foo; fn run_a() { foo(); } }\nmod b { use crate::y::foo; fn run_b() { foo(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let run_a = &nodes_named(&b, "run_a")[0].id;
        let run_b = &nodes_named(&b, "run_b")[0].id;
        let foos = nodes_named(&b, "foo");
        let foo_x = &foos.iter().find(|n| n.id.mod_path == vec!["x"]).unwrap().id;
        let foo_y = &foos.iter().find(|n| n.id.mod_path == vec!["y"]).unwrap().id;
        assert!(has_edge(&b, run_a, foo_x));
        assert!(!has_edge(&b, run_a, foo_y));
        assert!(has_edge(&b, run_b, foo_y));
        assert!(!has_edge(&b, run_b, foo_x));
    }

    #[test]
    fn gi5_parent_import_not_in_child() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod x { pub fn f() {} }\nuse crate::x::f;\nmod child { fn g() { f(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "f");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::NotFound);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn gi6_unsupported_binding_all_bare_calls_unresolved() {
        let r = TestRepo::new();
        // R15 amendment: simple `for _x in v` no longer taints unrelated calls;
        // destructuring `for (_a, _b) in v` remains conservatively tainted inside the loop body.
        r.write(
            "src/lib.rs",
            "fn foo() {}\nfn run(v: &[(i32, i32)]) { for (_a, _b) in v { foo(); } }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "foo");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::UnsupportedBindingForm);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn gi7_function_body_use_all_bare_calls_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod x { pub fn foo() {} }\nfn run() { use crate::x::foo; foo(); }\n",
        );
        r.commit("init");
        let b = r.build();
        let u = unresolved_for(&b, "foo");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].reason, UnresolvedReason::FunctionBodyImport);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn gi8_out_of_line_mod_resolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod engine;\nfn run() { crate::engine::process(); }\n",
        );
        r.write("src/engine.rs", "pub fn process() {}\n");
        r.commit("init");
        let b = r.build();
        let process = &nodes_named(&b, "process")[0].id;
        let run = &nodes_named(&b, "run")[0].id;
        assert_eq!(process.mod_path, vec!["engine".to_string()]);
        assert!(has_edge(&b, run, process));
    }

    #[test]
    fn gi9_nested_out_of_line_chain() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod engine;\nfn top() { crate::engine::core::run(); }\n",
        );
        r.write("src/engine.rs", "pub mod core;\n");
        r.write("src/engine/core.rs", "pub fn run() {}\n");
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let top = &nodes_named(&b, "top")[0].id;
        assert_eq!(run.mod_path, vec!["engine".to_string(), "core".to_string()]);
        assert!(has_edge(&b, top, run));
    }

    #[test]
    fn gi10_inline_then_out_of_line_correct_path() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod outer { pub mod inner; }\nfn top() { crate::outer::inner::go(); }\n",
        );
        r.write("src/outer/inner.rs", "pub fn go() {}\n");
        r.commit("init");
        let b = r.build();
        let go = &nodes_named(&b, "go")[0].id;
        let top = &nodes_named(&b, "top")[0].id;
        assert_eq!(go.mod_path, vec!["outer".to_string(), "inner".to_string()]);
        assert!(has_edge(&b, top, go));
    }

    #[test]
    fn gi11_unused_file_unowned() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn caller() { helper(); }\n");
        r.write("src/unused.rs", "fn helper() {}\n");
        r.commit("init");
        let b = r.build();
        let helper = &nodes_named(&b, "helper")[0].id;
        assert_eq!(helper.crate_id, CrateId::unowned());
        assert_eq!(b.graph.edge_count(), 0);
        assert_eq!(
            unresolved_for(&b, "helper")[0].reason,
            UnresolvedReason::NotFound
        );
    }

    #[test]
    fn gi12_ambiguous_module_file_unresolved() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "mod engine;\n");
        r.write("src/engine.rs", "pub fn a() {}\n");
        r.write("src/engine/mod.rs", "pub fn b() {}\n");
        r.commit("init");
        let files = git::list_rs_files(r.path(), "HEAD").unwrap();
        let roots = discover_crate_roots(&files);
        let (ownership, diags) =
            resolve_module_ownership(r.path(), "HEAD", &files, &roots).unwrap();
        assert!(
            diags
                .iter()
                .any(|d| d.status == ModuleResolutionStatus::AmbiguousModuleFile)
        );
        assert_eq!(ownership["src/engine.rs"], FileOwnership::Unowned);
        assert_eq!(ownership["src/engine/mod.rs"], FileOwnership::Unowned);
    }

    #[test]
    fn gi13_same_named_types_no_cross() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod db { struct Service; impl Service { fn save(&self) {} fn call(&self) { self.save(); } } }\nmod log { struct Service; impl Service { fn save(&self) {} } }\n",
        );
        r.commit("init");
        let b = r.build();
        let call = &nodes_named(&b, "call")[0].id;
        let db_save = &nodes_named(&b, "save")
            .into_iter()
            .find(|n| n.id.mod_path == vec!["db"])
            .unwrap()
            .id;
        let log_save = &nodes_named(&b, "save")
            .into_iter()
            .find(|n| n.id.mod_path == vec!["log"])
            .unwrap()
            .id;
        assert!(has_edge(&b, call, db_save));
        assert!(!has_edge(&b, call, log_save));
    }

    #[test]
    fn gi14_dirty_working_tree_independent() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn committed() { target(); }\nfn target() {}\n",
        );
        let sha = r.commit("init");
        std::fs::write(r.path().join("src/lib.rs"), "fn overwritten() {}\n").unwrap();
        let b = build_graph(r.path(), &sha).unwrap();
        assert_eq!(b.graph.edge_count(), 1);
        assert_eq!(nodes_named(&b, "overwritten").len(), 0);
    }

    #[test]
    fn gi15_nested_local_fn_excluded_from_candidates() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn outer() {\n    fn helper() {}\n    helper();\n}\nfn other() {\n    helper();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let helper = nodes_named(&b, "helper")[0];
        assert!(helper.is_local_fn);
        assert_eq!(b.graph.edge_count(), 0);
        let unresolved = unresolved_for(&b, "helper");
        assert_eq!(unresolved.len(), 2);
        assert!(
            unresolved
                .iter()
                .all(|u| u.reason == UnresolvedReason::NotFound)
        );
    }

    #[test]
    fn gi16_deterministic_across_runs() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod b;\nmod a;\nfn root() { crate::a::one(); crate::b::two(); missing(); }\n",
        );
        r.write("src/a.rs", "pub fn one() {}\n");
        r.write("src/b.rs", "pub fn two() { crate::a::one(); }\n");
        r.commit("init");

        let b1 = r.build();
        let b2 = r.build();
        let n1: Vec<_> = b1.node_lookup.iter().collect();
        let n2: Vec<_> = b2.node_lookup.iter().collect();
        assert_eq!(n1, n2);
        let e1: Vec<_> = b1
            .graph
            .edge_references()
            .map(|e| (e.source(), e.target(), e.weight().clone()))
            .collect();
        let e2: Vec<_> = b2
            .graph
            .edge_references()
            .map(|e| (e.source(), e.target(), e.weight().clone()))
            .collect();
        assert_eq!(e1, e2);
        assert_eq!(b1.unresolved_calls, b2.unresolved_calls);
    }

    #[test]
    fn gi17_standard_cargo_layout() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "mod engine;\n");
        r.write("src/engine.rs", "pub fn run() {}\n");
        r.write("src/main.rs", "fn main() {}\n");
        r.write("src/bin/worker.rs", "fn main() {}\n");
        r.write("src/unused.rs", "fn stray() {}\n");
        r.commit("init");

        let files = git::list_rs_files(r.path(), "HEAD").unwrap();
        let roots = discover_crate_roots(&files);
        assert_eq!(roots.len(), 3);
        let (ownership, _) = resolve_module_ownership(r.path(), "HEAD", &files, &roots).unwrap();
        match &ownership["src/engine.rs"] {
            FileOwnership::OwnedBy(co) => assert_eq!(co.crate_id.root_file, "src/lib.rs"),
            other => panic!("expected OwnedBy lib.rs, got {other:?}"),
        }
        assert_eq!(ownership["src/unused.rs"], FileOwnership::Unowned);
    }

    #[test]
    fn gi18_shared_file_per_crate_identity() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod shared;\nfn from_lib() { crate::shared::helper(); }\n",
        );
        r.write(
            "src/main.rs",
            "mod shared;\nfn main() { crate::shared::helper(); }\n",
        );
        r.write("src/shared.rs", "pub fn helper() {}\n");
        r.commit("init");

        let b = r.build();
        let helpers = nodes_named(&b, "helper");
        assert_eq!(helpers.len(), 2);
        assert_ne!(helpers[0].id.crate_id, helpers[1].id.crate_id);
        assert_eq!(b.graph.edge_count(), 0);
        let u = unresolved_for(&b, "helper");
        assert_eq!(u.len(), 2);
        assert!(
            u.iter()
                .all(|c| c.reason == UnresolvedReason::SharedFileOwnership)
        );
    }

    #[test]
    fn gi19_two_unowned_files_no_cross_resolution() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "pub fn entry() {}\n");
        r.write(
            "src/unused_a.rs",
            "fn local_ok() {}\nfn caller() { local_ok(); helper(); }\n",
        );
        r.write("src/unused_b.rs", "fn helper() {}\n");
        r.commit("init");

        let b = r.build();
        let caller = &nodes_named(&b, "caller")[0].id;
        let local_ok = &nodes_named(&b, "local_ok")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;
        assert!(has_edge(&b, caller, local_ok));
        assert!(!has_edge(&b, caller, helper));
        assert_eq!(
            unresolved_for(&b, "helper")[0].reason,
            UnresolvedReason::NotFound
        );
    }

    #[test]
    fn gi20_closure_call_in_owned_file_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn helper() {}\nfn f() { let _g = || { helper(); }; }\n",
        );
        r.commit("init");
        let b = r.build();
        assert_eq!(b.graph.edge_count(), 0);
        assert_eq!(
            unresolved_for(&b, "helper")[0].reason,
            UnresolvedReason::InsideClosure
        );
    }

    #[test]
    fn gi21_single_level_module_alias_resolves() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod svc;\nuse crate::svc as s;\nfn run() { s::save(); }\n",
        );
        r.write("src/svc.rs", "pub fn save() {}\n");
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let save = &nodes_named(&b, "save")[0].id;
        assert!(has_edge(&b, run, save));
    }

    #[test]
    fn gi22_unsupported_param_pattern_all_calls_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn a() {}\nfn f((_x, _y): (i32, i32)) { a(); }\n",
        );
        r.commit("init");
        let b = r.build();
        assert_eq!(b.graph.edge_count(), 0);
        assert_eq!(
            unresolved_for(&b, "a")[0].reason,
            UnresolvedReason::UnsupportedBindingForm
        );
    }

    #[test]
    fn gi23_heuristic_root_rule3_no_cross_file() {
        let r = TestRepo::new();
        r.write(
            "a/b/c/src/lib.rs",
            "mod other;\nfn caller() { helper(); }\n",
        );
        r.write("a/b/c/src/other.rs", "fn helper() {}\n");
        r.commit("init");
        let b = r.build();
        let caller = &nodes_named(&b, "caller")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;
        assert!(!has_edge(&b, caller, helper));
        assert_eq!(b.graph.edge_count(), 0);
        assert_eq!(
            unresolved_for(&b, "helper")[0].reason,
            UnresolvedReason::NotFound
        );
    }

    // -----------------------------------------------------------------------
    // Additional targeted Step 2c tests
    // -----------------------------------------------------------------------

    #[test]
    fn end_to_end_call_chain_and_evidence() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn calculate_price() {}\n\nfn generate_invoice() {\n    calculate_price();\n}\n\nfn send_payment() {\n    generate_invoice();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let calc = &nodes_named(&b, "calculate_price")[0].id;
        let inv = &nodes_named(&b, "generate_invoice")[0].id;
        let pay = &nodes_named(&b, "send_payment")[0].id;

        assert_eq!(b.graph.node_count(), 3);
        assert_eq!(b.graph.edge_count(), 2);
        assert!(b.unresolved_calls.is_empty());

        let e1 = edges_between(&b, pay, inv);
        assert_eq!(e1.len(), 1);
        assert_eq!(e1[0].call_site_start_line, 8);
        assert_eq!(e1[0].call_site_start_col, 5);

        let e2 = edges_between(&b, inv, calc);
        assert_eq!(e2.len(), 1);
        assert_eq!(e2[0].call_site_start_line, 4);
        assert_eq!(e2[0].call_site_start_col, 5);
    }

    #[test]
    fn shadowed_free_fn_name_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn save() {}\nfn run() { let save = || {}; save(); }\n",
        );
        r.commit("init");
        let b = r.build();
        assert_eq!(b.graph.edge_count(), 0);
        assert_eq!(
            unresolved_for(&b, "save")[0].reason,
            UnresolvedReason::PossibleLocalShadow
        );
    }

    #[test]
    fn duplicate_module_alias_and_multi_segment_alias() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod a { pub mod sub { pub fn foo() {} } }\nmod b { pub fn foo() {} }\nuse crate::a as x;\nuse crate::b as x;\nuse crate::a as y;\nfn dup() { x::foo(); }\nfn deep() { y::sub::foo(); }\n",
        );
        r.commit("init");
        let b = r.build();
        let dup = unresolved_for(&b, "foo")
            .into_iter()
            .find(|u| u.caller_id.fn_name == "dup")
            .unwrap();
        assert_eq!(dup.reason, UnresolvedReason::DuplicateAlias);
        let deep = unresolved_for(&b, "foo")
            .into_iter()
            .find(|u| u.caller_id.fn_name == "deep")
            .unwrap();
        assert_eq!(deep.reason, UnresolvedReason::AliasPathTooComplex);
        assert_eq!(b.graph.edge_count(), 0);
    }

    #[test]
    fn complex_callee_and_invalid_super_unresolved() {
        let r = TestRepo::new();
        r.write("src/lib.rs", "fn run(f: fn()) { (f)(); super::nope(); }\n");
        r.commit("init");
        let b = r.build();
        assert_eq!(b.graph.edge_count(), 0);
        assert!(
            b.unresolved_calls
                .iter()
                .any(|u| u.reason == UnresolvedReason::ComplexCallee)
        );
        assert_eq!(
            unresolved_for(&b, "nope")[0].reason,
            UnresolvedReason::InvalidSuperPath
        );
    }

    #[test]
    fn ambiguous_import_classification_reported() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod a { pub mod b {} pub fn b() {} }\nuse crate::a::b as x;\nfn run() { x(); }\n",
        );
        r.commit("init");
        let b = r.build();
        assert_eq!(b.graph.edge_count(), 0);
        assert_eq!(
            unresolved_for(&b, "x")[0].reason,
            UnresolvedReason::AmbiguousImportClassification
        );
    }

    #[test]
    fn unsupported_path_attr_and_missing_mod_diagnostics() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "#[path = \"custom.rs\"]\nmod custom;\nmod missing;\n",
        );
        r.commit("init");
        let files = git::list_rs_files(r.path(), "HEAD").unwrap();
        let roots = discover_crate_roots(&files);
        let (_, diags) = resolve_module_ownership(r.path(), "HEAD", &files, &roots).unwrap();
        assert!(diags.iter().any(|d| d.declared_name == "custom"
            && d.status == ModuleResolutionStatus::UnsupportedPathAttribute));
        assert!(
            diags.iter().any(|d| d.declared_name == "missing"
                && d.status == ModuleResolutionStatus::FileNotFound)
        );
    }

    #[test]
    fn external_call_remains_unresolved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "use std::fs::read_to_string;\nfn run() { read_to_string(\"x\"); }\n",
        );
        r.commit("init");
        let b = r.build();
        assert_eq!(b.graph.edge_count(), 0);
        assert_eq!(
            unresolved_for(&b, "read_to_string")[0].reason,
            UnresolvedReason::UnresolvableImport
        );
    }

    #[test]
    fn local_mod_child_call_resolves() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod inner { pub fn work() {} }\nfn run() { inner::work(); }\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let work = &nodes_named(&b, "work")[0].id;
        assert!(has_edge(&b, run, work));
    }

    // -----------------------------------------------------------------------
    // R15 Lexical Binding-Scope Tracking regression tests
    // -----------------------------------------------------------------------

    #[test]
    fn r15_call_before_if_let_and_in_else_resolve_while_then_is_tainted() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn before() {}\nfn opt() -> Option<i32> { None }\nfn in_then() {}\nfn in_else() {}\nfn run() {\n    before();\n    if let Some(_x) = opt() {\n        in_then();\n    } else {\n        in_else();\n    }\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        assert!(has_edge(&b, run, &nodes_named(&b, "before")[0].id));
        assert!(has_edge(&b, run, &nodes_named(&b, "opt")[0].id));
        assert!(has_edge(&b, run, &nodes_named(&b, "in_else")[0].id));
        assert_eq!(
            unresolved_for(&b, "in_then")[0].reason,
            UnresolvedReason::UnsupportedBindingForm
        );
    }

    #[test]
    fn r15_simple_for_resolves_iter_body_and_after() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn items() -> [i32; 1] { [1] }\nfn inner() {}\nfn after() {}\nfn run() {\n    for x in items() {\n        let _ = x;\n        inner();\n    }\n    after();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        assert!(has_edge(&b, run, &nodes_named(&b, "items")[0].id));
        assert!(has_edge(&b, run, &nodes_named(&b, "inner")[0].id));
        assert!(has_edge(&b, run, &nodes_named(&b, "after")[0].id));
    }

    #[test]
    fn r15_simple_for_shadows_matching_callee_only_inside_loop() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn items() -> [i32; 1] { [1] }\nfn helper() {}\nfn run() {\n    for helper in items() {\n        helper();\n    }\n    helper();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        assert!(has_edge(&b, run, &nodes_named(&b, "items")[0].id));
        let u = unresolved_for(&b, "helper");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].call_site_start_line, 5);
        assert_eq!(u[0].reason, UnresolvedReason::PossibleLocalShadow);
        assert!(has_edge(&b, run, &nodes_named(&b, "helper")[0].id));
    }

    #[test]
    fn r15_destructuring_for_taints_body_only() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn items() -> [(i32, i32); 1] { [(1, 2)] }\nfn inner() {}\nfn after() {}\nfn run() {\n    for (_a, _b) in items() {\n        inner();\n    }\n    after();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        assert!(has_edge(&b, run, &nodes_named(&b, "items")[0].id));
        assert!(has_edge(&b, run, &nodes_named(&b, "after")[0].id));
        assert_eq!(
            unresolved_for(&b, "inner")[0].reason,
            UnresolvedReason::UnsupportedBindingForm
        );
    }

    #[test]
    fn r15_match_scrutinee_and_after_resolve_while_guard_and_arm_tainted() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn get_val() -> Option<i32> { None }\nfn guard() -> bool { true }\nfn arm() {}\nfn after() {}\nfn run() {\n    match get_val() {\n        Some(_x) if guard() => arm(),\n        _ => {},\n    }\n    after();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        assert!(has_edge(&b, run, &nodes_named(&b, "get_val")[0].id));
        assert!(has_edge(&b, run, &nodes_named(&b, "after")[0].id));
        assert_eq!(
            unresolved_for(&b, "guard")[0].reason,
            UnresolvedReason::UnsupportedBindingForm
        );
        assert_eq!(
            unresolved_for(&b, "arm")[0].reason,
            UnresolvedReason::UnsupportedBindingForm
        );
    }

    #[test]
    fn r15_let_else_distinguishes_simple_vs_destructuring() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn load() -> Option<i32> { None }\nfn fallback() {}\nfn after_simple() {}\nfn after_destr() {}\nfn simple_case() {\n    let x = load() else { fallback(); return; };\n    let _ = x;\n    after_simple();\n}\nfn destr_case() {\n    let Some(_x) = load() else { fallback(); return; };\n    after_destr();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let simple = &nodes_named(&b, "simple_case")[0].id;
        let destr = &nodes_named(&b, "destr_case")[0].id;
        assert!(has_edge(&b, simple, &nodes_named(&b, "load")[0].id));
        assert!(has_edge(&b, simple, &nodes_named(&b, "fallback")[0].id));
        assert!(has_edge(&b, simple, &nodes_named(&b, "after_simple")[0].id));

        assert!(has_edge(&b, destr, &nodes_named(&b, "load")[0].id));
        assert!(has_edge(&b, destr, &nodes_named(&b, "fallback")[0].id));
        assert_eq!(
            unresolved_for(&b, "after_destr")[0].reason,
            UnresolvedReason::UnsupportedBindingForm
        );
    }

    #[test]
    fn r15_block_scope_exit_and_self_initializer() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn helper() -> i32 { 1 }\nfn run() {\n    {\n        let helper = helper();\n        helper();\n        let _ = helper;\n    }\n    helper();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;
        let resolved_edges = edges_between(&b, run, helper);
        // Line 4 (RHS initializer) and line 8 (after inner block exits) resolve!
        assert_eq!(resolved_edges.len(), 2);
        let u = unresolved_for(&b, "helper");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].call_site_start_line, 5);
        assert_eq!(u[0].reason, UnresolvedReason::PossibleLocalShadow);
    }

    #[test]
    fn r15_let_chain_and_while_let_scoped_correctly() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn first() -> Option<i32> { None }\nfn second() -> Option<i32> { None }\nfn body() {}\nfn alt() {}\nfn next() -> Option<i32> { None }\nfn done() {}\nfn run_if() {\n    if let Some(_a) = first() && let Some(_b) = second() {\n        body();\n    } else {\n        alt();\n    }\n}\nfn run_while() {\n    while let Some(_x) = next() {\n        body();\n    }\n    done();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run_if = &nodes_named(&b, "run_if")[0].id;
        let run_while = &nodes_named(&b, "run_while")[0].id;
        assert!(has_edge(&b, run_if, &nodes_named(&b, "first")[0].id));
        assert!(has_edge(&b, run_if, &nodes_named(&b, "alt")[0].id));
        assert_eq!(
            unresolved_for(&b, "second")[0].reason,
            UnresolvedReason::UnsupportedBindingForm
        );
        assert!(has_edge(&b, run_while, &nodes_named(&b, "next")[0].id));
        assert!(has_edge(&b, run_while, &nodes_named(&b, "done")[0].id));
        let body_u = unresolved_for(&b, "body");
        assert_eq!(body_u.len(), 2);
        assert!(
            body_u
                .iter()
                .all(|u| u.reason == UnresolvedReason::UnsupportedBindingForm)
        );
    }

    #[test]
    fn r15_explicit_path_anchors_never_shadowed_by_locals() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "mod foo {\n    pub fn bar() {}\n    pub mod sub {\n        pub fn call_super() {\n            let foo = 1;\n            let _ = foo;\n            super::bar();\n        }\n    }\n}\nfn run() {\n    let foo = 1;\n    let _ = foo;\n    crate::foo::bar();\n    self::foo::bar();\n}\nfn alias_shadowed() {\n    let foo = 1;\n    let _ = foo;\n    foo::bar();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        let bar = &nodes_named(&b, "bar")[0].id;
        let call_super = &nodes_named(&b, "call_super")[0].id;
        // crate::foo::bar() and self::foo::bar() resolve despite local `foo`.
        assert_eq!(edges_between(&b, run, bar).len(), 2);
        // super::bar() resolves despite local `foo`.
        assert!(has_edge(&b, call_super, bar));
        // Unanchored `foo::bar()` IS shadowed by local `foo`.
        let u = unresolved_for(&b, "bar");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].caller_id.fn_name, "alias_shadowed");
        assert_eq!(u[0].reason, UnresolvedReason::PossibleLocalShadow);
    }

    #[test]
    fn r15_closure_and_nested_fn_isolation_preserved() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn helper() {}\nfn outer() {\n    let _c = |helper: i32| {\n        let _d = || { helper(); };\n        helper();\n    };\n    fn inner() {\n        let (_a, _b) = (1, 2);\n        helper();\n    }\n    helper();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let outer = &nodes_named(&b, "outer")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;
        assert!(has_edge(&b, outer, helper));
        let u = unresolved_for(&b, "helper");
        let closure_count = u
            .iter()
            .filter(|x| x.reason == UnresolvedReason::InsideClosure)
            .count();
        let inner_unsupported = u
            .iter()
            .filter(|x| x.reason == UnresolvedReason::UnsupportedBindingForm)
            .count();
        assert_eq!(closure_count, 2);
        assert_eq!(inner_unsupported, 1);
    }

    #[test]
    fn r15_destructuring_let_only_taints_subsequent_statements() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn make() -> (i32, i32) { (1, 2) }\nfn after() {}\nfn run() {\n    let (_a, _b) = make();\n    after();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let run = &nodes_named(&b, "run")[0].id;
        assert!(has_edge(&b, run, &nodes_named(&b, "make")[0].id));
        assert_eq!(
            unresolved_for(&b, "after")[0].reason,
            UnresolvedReason::UnsupportedBindingForm
        );
    }

    #[test]
    fn r15_parameter_shadow_and_determinism() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn helper() {}\nfn shadowed(helper: fn()) {\n    {\n        helper();\n    }\n}\n",
        );
        r.commit("init");
        let b1 = r.build();
        let b2 = r.build();
        assert_eq!(
            unresolved_for(&b1, "helper")[0].reason,
            UnresolvedReason::PossibleLocalShadow
        );
        assert_eq!(b1.unresolved_calls, b2.unresolved_calls);
        assert_eq!(b1.graph.edge_count(), b2.graph.edge_count());
    }

    #[test]
    fn r15_nested_fn_inside_closure_preserves_inside_closure_and_isolation() {
        let r = TestRepo::new();
        r.write(
            "src/lib.rs",
            "fn helper() {}\nfn outer() {\n    let _c = || {\n        fn inner_in_closure() {\n            let (_a, _b) = (1, 2);\n            helper();\n        }\n        inner_in_closure();\n        helper();\n    };\n    helper();\n}\n",
        );
        r.commit("init");
        let b = r.build();
        let outer = &nodes_named(&b, "outer")[0].id;
        let helper = &nodes_named(&b, "helper")[0].id;

        // Outer call after the closure is unaffected by closure or nested fn bindings.
        assert!(has_edge(&b, outer, helper));
        assert_eq!(edges_between(&b, outer, helper).len(), 1);

        // Both calls to `helper()` inside the closure (including inside `inner_in_closure`)
        // preserve R14 InsideClosure semantics (Rule 0.1 wins over UnsupportedBindingForm).
        let u_helper = unresolved_for(&b, "helper");
        assert_eq!(u_helper.len(), 2);
        assert!(
            u_helper
                .iter()
                .all(|u| u.reason == UnresolvedReason::InsideClosure)
        );
        assert!(
            u_helper
                .iter()
                .any(|u| u.caller_id.fn_name == "inner_in_closure" && u.call_site_start_line == 6)
        );
        assert!(
            u_helper
                .iter()
                .any(|u| u.caller_id.fn_name == "outer" && u.call_site_start_line == 9)
        );

        // Direct call to `inner_in_closure()` inside the closure is also InsideClosure.
        let u_inner = unresolved_for(&b, "inner_in_closure");
        assert_eq!(u_inner.len(), 1);
        assert_eq!(u_inner[0].reason, UnresolvedReason::InsideClosure);
    }
}
