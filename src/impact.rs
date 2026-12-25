/// impact.rs — Two-pass shortest-path BFS impact analysis (Phase 2, Step 2d)
///
/// Implements the frozen R14 specification (`docs/phase2-architecture-r14.md` §14–§15):
/// - Converts Phase 1 `ChangedFunction` entries into `ChangedFunctionRef`s
/// - Matches changed references to target-snapshot `SymbolId`s deterministically
/// - Runs reverse multi-source BFS (Pass 1) for exact shortest hop distances
/// - Sets final predecessor/destination labels in `(dist, SymbolId)` order (Pass 2)
/// - Reconstructs caller-to-callee `CallStep` paths with exact source evidence
/// - Keeps `unresolved_calls` strictly separate from resolved impact traversal
///
/// All maps and sets use `BTreeMap`/`BTreeSet` — no `HashMap`/`HashSet`.
use crate::diff::ChangedFunction;
use crate::graph::{GraphBundle, UnresolvedCall};
use crate::parser::SymbolId;
use petgraph::Direction;
use petgraph::graph::NodeIndex;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

// ---------------------------------------------------------------------------
// Public data types (R14 §14.1, §15.1, §15.3)
// ---------------------------------------------------------------------------

/// One call-site hop along a resolved caller-to-callee path to a changed function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStep {
    pub caller_id: SymbolId,
    pub call_site_file: String,
    pub call_site_start_line: u32,
    pub call_site_start_col: u32,
    pub call_site_end_line: u32,
    pub call_site_end_col: u32,
}

/// A function impacted directly or transitively by one or more changed functions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactedFunction {
    pub id: SymbolId,
    pub start_line: u32,
    pub end_line: u32,
    /// Caller-to-callee order. `path[0]` is this impacted function; `path[last]`
    /// is the direct caller of the changed function. The changed function itself
    /// is NOT included in `path_to_changed`.
    pub path_to_changed: Vec<CallStep>,
}

/// Complete deterministic result of Step 2d impact analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactResult {
    /// Sorted by `ImpactedFunction.id`.
    pub impacted: Vec<ImpactedFunction>,
    /// Carried through from `GraphBundle` — never traversed as impact edges.
    pub unresolved_calls: Vec<UnresolvedCall>,
    /// Sorted by `(file, fn_name)`.
    pub skipped_changed: Vec<SkippedChanged>,
}

/// Which side of the Git diff produced a changed function entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiffSide {
    Old,
    New,
}

/// Reference to a Phase 1 changed function before matching against the graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFunctionRef {
    pub fn_name: String,
    /// From `FileDiff.new_path` (New side) or `FileDiff.old_path` (Old side).
    pub file: String,
    pub start_line: u32,
    pub end_line: u32,
    pub side: DiffSide,
}

/// Outcome of matching a `ChangedFunctionRef` against nodes in `GraphBundle`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchResult {
    Confirmed(SymbolId),
    Probable(SymbolId),
    Ambiguous(Vec<SymbolId>),
    NotFound,
}

/// Changed function that could not be uniquely mapped into the target graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedChanged {
    pub fn_name: String,
    pub file: String,
    pub side: DiffSide,
    pub reason: SkippedReason,
    pub candidates: Vec<SymbolId>,
}

/// Reason a changed function was skipped during impact matching (R14 §15.3).
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)] // Full R14 enum variant set preserved as specified.
pub enum SkippedReason {
    FunctionDeleted,
    FileDeleted,
    FunctionDeletedOrMoved,
    AmbiguousMatch,
    CrateNotDiscovered,
    ModuleOwnershipUnverified,
}

/// Predecessor metadata recorded during Pass 2 label-setting (R14 §14.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PredEntry {
    pub predecessor_node: NodeIndex,
    pub path_dest: NodeIndex,
    pub path_length: u32,
    pub call_site_file: String,
    pub call_site_start_line: u32,
    pub call_site_start_col: u32,
    pub call_site_end_line: u32,
    pub call_site_end_col: u32,
}

// ---------------------------------------------------------------------------
// Public API (R14 §15.1, §15.2, §14.2)
// ---------------------------------------------------------------------------

/// Convert Phase 1 `ChangedFunction` records for a single file/side into
/// `ChangedFunctionRef`s without altering Phase 1 signatures.
pub fn build_changed_refs(
    file: &str,
    changed_functions: &[ChangedFunction],
    side: DiffSide,
) -> Vec<ChangedFunctionRef> {
    changed_functions
        .iter()
        .map(|f| ChangedFunctionRef {
            fn_name: f.name.clone(),
            file: file.to_string(),
            start_line: f.start_line,
            end_line: f.end_line,
            side,
        })
        .collect()
}

/// Match a `ChangedFunctionRef` to a target-snapshot `SymbolId` per R14 §15.2.
pub fn match_changed_ref(bundle: &GraphBundle, changed_ref: &ChangedFunctionRef) -> MatchResult {
    if changed_ref.side == DiffSide::Old {
        return MatchResult::NotFound;
    }

    // Step A — Exact match: (file, fn_name, start_line).
    let mut exact: Vec<SymbolId> = bundle
        .graph
        .node_weights()
        .filter(|n| {
            n.id.file == changed_ref.file
                && n.id.fn_name == changed_ref.fn_name
                && n.start_line == changed_ref.start_line
        })
        .map(|n| n.id.clone())
        .collect();
    exact.sort();

    match exact.len() {
        1 => return MatchResult::Confirmed(exact.into_iter().next().unwrap()),
        len if len > 1 => return MatchResult::Ambiguous(exact),
        _ => {}
    }

    // Step B — Line-shift match: (file, fn_name).
    let mut probable: Vec<SymbolId> = bundle
        .graph
        .node_weights()
        .filter(|n| n.id.file == changed_ref.file && n.id.fn_name == changed_ref.fn_name)
        .map(|n| n.id.clone())
        .collect();
    probable.sort();

    match probable.len() {
        1 => MatchResult::Probable(probable.into_iter().next().unwrap()),
        len if len > 1 => MatchResult::Ambiguous(probable),
        _ => MatchResult::NotFound,
    }
}

/// Compute all functions directly or transitively impacted by `changed_refs`
/// using the R14 §14.2 two-pass shortest-path reverse BFS.
pub fn find_impacted(bundle: &GraphBundle, changed_refs: &[ChangedFunctionRef]) -> ImpactResult {
    let mut changed_nodes: BTreeSet<NodeIndex> = BTreeSet::new();
    let mut skipped_changed: Vec<SkippedChanged> = Vec::new();

    for cref in changed_refs {
        match match_changed_ref(bundle, cref) {
            MatchResult::Confirmed(id) | MatchResult::Probable(id) => {
                if let Some(&idx) = bundle.node_lookup.get(&id) {
                    changed_nodes.insert(idx);
                } else {
                    skipped_changed.push(SkippedChanged {
                        fn_name: cref.fn_name.clone(),
                        file: cref.file.clone(),
                        side: cref.side,
                        reason: SkippedReason::FunctionDeletedOrMoved,
                        candidates: Vec::new(),
                    });
                }
            }
            MatchResult::Ambiguous(mut candidates) => {
                candidates.sort();
                skipped_changed.push(SkippedChanged {
                    fn_name: cref.fn_name.clone(),
                    file: cref.file.clone(),
                    side: cref.side,
                    reason: SkippedReason::AmbiguousMatch,
                    candidates,
                });
            }
            MatchResult::NotFound => {
                skipped_changed.push(SkippedChanged {
                    fn_name: cref.fn_name.clone(),
                    file: cref.file.clone(),
                    side: cref.side,
                    reason: SkippedReason::FunctionDeletedOrMoved,
                    candidates: Vec::new(),
                });
            }
        }
    }

    skipped_changed
        .sort_by(|a, b| (&a.file, &a.fn_name, a.side).cmp(&(&b.file, &b.fn_name, b.side)));

    let (impacted, _pred_map) = run_two_pass_bfs(bundle, &changed_nodes);

    ImpactResult {
        impacted,
        unresolved_calls: bundle.unresolved_calls.clone(),
        skipped_changed,
    }
}

// ---------------------------------------------------------------------------
// Core two-pass reverse BFS (R14 §14.2)
// ---------------------------------------------------------------------------

/// Execute Pass 1 (shortest distances via reverse BFS) and Pass 2 (deterministic
/// label-setting in `(dist, SymbolId)` order), returning sorted impacted functions
/// and the finalized `pred_map`.
pub(crate) fn run_two_pass_bfs(
    bundle: &GraphBundle,
    changed_nodes: &BTreeSet<NodeIndex>,
) -> (Vec<ImpactedFunction>, BTreeMap<NodeIndex, PredEntry>) {
    let graph = &bundle.graph;

    if changed_nodes.is_empty() {
        return (Vec::new(), BTreeMap::new());
    }

    // --- Pass 1: Multi-source reverse BFS for shortest distances -----------
    let mut dist: BTreeMap<NodeIndex, u32> =
        graph.node_indices().map(|idx| (idx, u32::MAX)).collect();
    let mut frontier: VecDeque<(NodeIndex, u32)> = VecDeque::new();

    // Seed changed nodes in SymbolId sorted order.
    let mut seeded: Vec<NodeIndex> = changed_nodes
        .iter()
        .copied()
        .filter(|idx| graph.node_weight(*idx).is_some())
        .collect();
    seeded.sort_by(|&a, &b| graph[a].id.cmp(&graph[b].id));

    for c in seeded {
        dist.insert(c, 0);
        frontier.push_back((c, 0));
    }

    while let Some((current, queued_dist)) = frontier.pop_front() {
        // Stale-entry check: skip if a shorter path was already recorded.
        let current_dist = dist.get(&current).copied().unwrap_or(u32::MAX);
        if current_dist < queued_dist {
            continue;
        }

        // Traverse reverse dependencies (callers) in SymbolId sorted order.
        let mut callers: Vec<NodeIndex> = graph
            .neighbors_directed(current, Direction::Incoming)
            .collect();
        callers.sort_by(|&a, &b| graph[a].id.cmp(&graph[b].id));
        callers.dedup();

        let next_dist = current_dist.saturating_add(1);
        for caller in callers {
            let caller_dist = dist.get(&caller).copied().unwrap_or(u32::MAX);
            if next_dist < caller_dist {
                dist.insert(caller, next_dist);
                frontier.push_back((caller, next_dist));
            }
        }
    }

    // --- Pass 2: Deterministic label-setting in (dist, SymbolId) order -----
    let mut impacted_nodes: Vec<(u32, NodeIndex)> = dist
        .iter()
        .filter(|(idx, d)| **d < u32::MAX && !changed_nodes.contains(idx))
        .map(|(&idx, &d)| (d, idx))
        .collect();
    impacted_nodes.sort_by(|&(da, na), &(db, nb)| (da, &graph[na].id).cmp(&(db, &graph[nb].id)));

    let mut pred_map: BTreeMap<NodeIndex, PredEntry> = BTreeMap::new();

    for (node_dist, n) in impacted_nodes {
        // Collect unique outgoing neighbors at exact distance `node_dist - 1`.
        let mut preds: BTreeSet<NodeIndex> = BTreeSet::new();
        for pred_node in graph.neighbors_directed(n, Direction::Outgoing) {
            let pd = dist.get(&pred_node).copied().unwrap_or(u32::MAX);
            if pd == node_dist - 1 {
                preds.insert(pred_node);
            }
        }

        let mut best: Option<PredEntry> = None;
        for pred_node in preds {
            let dest = if changed_nodes.contains(&pred_node) {
                pred_node
            } else if let Some(pred_entry) = pred_map.get(&pred_node) {
                pred_entry.path_dest
            } else {
                continue;
            };

            // Parallel-edge selection (§13): minimum (start_line, start_col, end_line, end_col).
            let Some(best_edge) = graph.edges_connecting(n, pred_node).min_by_key(|e| {
                let w = e.weight();
                (
                    w.call_site_start_line,
                    w.call_site_start_col,
                    w.call_site_end_line,
                    w.call_site_end_col,
                )
            }) else {
                continue;
            };
            let w = best_edge.weight();

            let candidate = PredEntry {
                predecessor_node: pred_node,
                path_dest: dest,
                path_length: node_dist,
                call_site_file: w.call_site_file.clone(),
                call_site_start_line: w.call_site_start_line,
                call_site_start_col: w.call_site_start_col,
                call_site_end_line: w.call_site_end_line,
                call_site_end_col: w.call_site_end_col,
            };

            best = Some(match best {
                None => candidate,
                Some(current_best) => better_of(graph, current_best, candidate),
            });
        }

        if let Some(chosen) = best {
            pred_map.insert(n, chosen);
        }
    }

    // --- Path reconstruction in caller-to-callee order (§14.2) -------------
    let mut impacted: Vec<ImpactedFunction> = Vec::with_capacity(pred_map.len());
    for (&n, start_entry) in &pred_map {
        let mut path_to_changed: Vec<CallStep> = Vec::new();
        let mut cursor = n;

        while !changed_nodes.contains(&cursor) {
            let Some(entry) = pred_map.get(&cursor) else {
                break;
            };
            path_to_changed.push(CallStep {
                caller_id: graph[cursor].id.clone(),
                call_site_file: entry.call_site_file.clone(),
                call_site_start_line: entry.call_site_start_line,
                call_site_start_col: entry.call_site_start_col,
                call_site_end_line: entry.call_site_end_line,
                call_site_end_col: entry.call_site_end_col,
            });
            cursor = entry.predecessor_node;
        }

        // Consistency invariant (§14.2): final cursor matches pred_map[n].path_dest.
        debug_assert_eq!(cursor, start_entry.path_dest);

        let node = &graph[n];
        impacted.push(ImpactedFunction {
            id: node.id.clone(),
            start_line: node.start_line,
            end_line: node.end_line,
            path_to_changed,
        });
    }

    impacted.sort_by(|a, b| a.id.cmp(&b.id));
    (impacted, pred_map)
}

/// Four-level deterministic `PredEntry` comparator (R14 §14.2):
/// 1. Smaller `path_length`
/// 2. Smaller `graph[path_dest].id`
/// 3. Earlier `(call_site_start_line, call_site_start_col)`
/// 4. Smaller `graph[predecessor_node].id`
///
/// If all four levels tie, keep `a`.
fn better_of(graph: &crate::graph::FunctionGraph, a: PredEntry, b: PredEntry) -> PredEntry {
    let key_a = (
        a.path_length,
        &graph[a.path_dest].id,
        a.call_site_start_line,
        a.call_site_start_col,
        &graph[a.predecessor_node].id,
    );
    let key_b = (
        b.path_length,
        &graph[b.path_dest].id,
        b.call_site_start_line,
        b.call_site_start_col,
        &graph[b.predecessor_node].id,
    );
    if key_b < key_a { b } else { a }
}

// ---------------------------------------------------------------------------
// Tests (R14 §18: IP1–IP20 + integration & edge-case tests)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{
        FunctionGraph, FunctionNode, ResolutionMethod, ResolvedEdge, UnresolvedCall,
        UnresolvedReason, build_graph,
    };
    use crate::parser::{CallKind, CrateConfidence, CrateId, ImplContext};
    use petgraph::graph::DiGraph;

    fn make_sym(name: &str, idx: u32) -> SymbolId {
        SymbolId {
            crate_id: CrateId {
                root_file: "src/lib.rs".into(),
                confidence: CrateConfidence::Conventional,
            },
            file: "src/lib.rs".into(),
            mod_path: Vec::new(),
            impl_context: ImplContext::Free,
            fn_name: name.into(),
            fn_def_index: idx,
        }
    }

    fn make_edge(line: u32, col: u32) -> ResolvedEdge {
        ResolvedEdge {
            call_site_file: "src/lib.rs".into(),
            call_site_start_line: line,
            call_site_start_col: col,
            call_site_end_line: line,
            call_site_end_col: col + 4,
            resolution_method: ResolutionMethod::UnambiguousFreeCall,
        }
    }

    struct BundleBuilder {
        graph: FunctionGraph,
        node_lookup: BTreeMap<SymbolId, NodeIndex>,
        unresolved_calls: Vec<UnresolvedCall>,
    }

    impl BundleBuilder {
        fn new() -> Self {
            BundleBuilder {
                graph: DiGraph::new(),
                node_lookup: BTreeMap::new(),
                unresolved_calls: Vec::new(),
            }
        }

        fn add_fn(&mut self, name: &str, idx: u32, start_line: u32, end_line: u32) -> NodeIndex {
            let id = make_sym(name, idx);
            let node = self.graph.add_node(FunctionNode {
                id: id.clone(),
                start_line,
                end_line,
                is_local_fn: false,
            });
            self.node_lookup.insert(id, node);
            node
        }

        fn add_call(&mut self, caller: NodeIndex, callee: NodeIndex, line: u32, col: u32) {
            self.graph.add_edge(caller, callee, make_edge(line, col));
        }

        fn add_unresolved(&mut self, caller: NodeIndex, callee_name: &str, line: u32, col: u32) {
            let caller_id = self.graph[caller].id.clone();
            self.unresolved_calls.push(UnresolvedCall {
                caller_id,
                call_site_file: "src/lib.rs".into(),
                call_site_start_line: line,
                call_site_start_col: col,
                call_site_end_line: line,
                call_site_end_col: col + 4,
                callee_name: callee_name.into(),
                path_prefix: Vec::new(),
                call_kind: CallKind::Free,
                reason: UnresolvedReason::NotFound,
                candidates: Vec::new(),
            });
        }

        fn finish(self) -> GraphBundle {
            GraphBundle {
                graph: self.graph,
                node_lookup: self.node_lookup,
                unresolved_calls: self.unresolved_calls,
                snapshot_ref: "HEAD".into(),
            }
        }
    }

    fn ref_new(bundle: &GraphBundle, node: NodeIndex) -> ChangedFunctionRef {
        let w = &bundle.graph[node];
        ChangedFunctionRef {
            fn_name: w.id.fn_name.clone(),
            file: w.id.file.clone(),
            start_line: w.start_line,
            end_line: w.end_line,
            side: DiffSide::New,
        }
    }

    fn impacted_names(result: &ImpactResult) -> Vec<&str> {
        result
            .impacted
            .iter()
            .map(|i| i.id.fn_name.as_str())
            .collect()
    }

    // -----------------------------------------------------------------------
    // IP1–IP20 (R14 §18)
    // -----------------------------------------------------------------------

    #[test]
    fn ip1_direct_caller_impacted() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 3);
        let b = bb.add_fn("b", 1, 5, 6);
        bb.add_call(a, b, 2, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, b)]);
        assert_eq!(impacted_names(&res), vec!["a"]);
        assert_eq!(res.impacted[0].path_to_changed.len(), 1);
        assert_eq!(
            res.impacted[0].path_to_changed[0],
            CallStep {
                caller_id: bundle.graph[a].id.clone(),
                call_site_file: "src/lib.rs".into(),
                call_site_start_line: 2,
                call_site_start_col: 5,
                call_site_end_line: 2,
                call_site_end_col: 9,
            }
        );
    }

    #[test]
    fn ip2_transitive_caller_impacted() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 3);
        let b = bb.add_fn("b", 1, 5, 7);
        let c = bb.add_fn("c", 2, 9, 10);
        bb.add_call(a, b, 2, 5);
        bb.add_call(b, c, 6, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, c)]);
        assert_eq!(impacted_names(&res), vec!["a", "b"]);
    }

    #[test]
    fn ip3_exact_path_a_b_c() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 3);
        let b = bb.add_fn("b", 1, 5, 7);
        let c = bb.add_fn("c", 2, 9, 10);
        bb.add_call(a, b, 2, 5);
        bb.add_call(b, c, 6, 9);
        let bundle = bb.finish();

        let changed: BTreeSet<NodeIndex> = [c].into_iter().collect();
        let (impacted, pred_map) = run_two_pass_bfs(&bundle, &changed);

        assert_eq!(pred_map[&a].path_dest, c);
        assert_eq!(pred_map[&b].path_dest, c);
        let imp_a = impacted.iter().find(|i| i.id.fn_name == "a").unwrap();
        assert_eq!(imp_a.path_to_changed.len(), 2);
        assert_eq!(imp_a.path_to_changed[0].caller_id, bundle.graph[a].id);
        assert_eq!(imp_a.path_to_changed[0].call_site_start_line, 2);
        assert_eq!(imp_a.path_to_changed[0].call_site_start_col, 5);
        assert_eq!(imp_a.path_to_changed[1].caller_id, bundle.graph[b].id);
        assert_eq!(imp_a.path_to_changed[1].call_site_start_line, 6);
        assert_eq!(imp_a.path_to_changed[1].call_site_start_col, 9);
    }

    #[test]
    fn ip4_non_caller_not_impacted() {
        let mut bb = BundleBuilder::new();
        let b = bb.add_fn("b", 0, 1, 2);
        let d = bb.add_fn("d", 1, 4, 6);
        let e = bb.add_fn("e", 2, 8, 9);
        bb.add_call(d, e, 5, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, b)]);
        assert!(res.impacted.is_empty());
    }

    #[test]
    fn ip5_changed_excluded() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 3);
        let b = bb.add_fn("b", 1, 5, 6);
        bb.add_call(a, b, 2, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, b)]);
        assert!(!impacted_names(&res).contains(&"b"));
    }

    #[test]
    fn ip6_mutual_recursion_terminates() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 3);
        let b = bb.add_fn("b", 1, 5, 7);
        bb.add_call(a, b, 2, 5);
        bb.add_call(b, a, 6, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, a)]);
        assert_eq!(impacted_names(&res), vec!["b"]);
    }

    #[test]
    fn ip7_self_loop_terminates() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 3);
        bb.add_call(a, a, 2, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, a)]);
        assert!(res.impacted.is_empty());
    }

    #[test]
    fn ip8_empty_changed_list() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 3);
        let b = bb.add_fn("b", 1, 5, 6);
        bb.add_call(a, b, 2, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[]);
        assert!(res.impacted.is_empty());
        assert!(res.skipped_changed.is_empty());
    }

    #[test]
    fn ip9_unresolved_not_propagated() {
        let mut bb = BundleBuilder::new();
        let b = bb.add_fn("b", 0, 1, 2);
        let c = bb.add_fn("c", 1, 4, 6);
        bb.add_unresolved(c, "b", 5, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, b)]);
        assert!(res.impacted.is_empty());
        assert_eq!(res.unresolved_calls.len(), 1);
        assert_eq!(res.unresolved_calls[0].callee_name, "b");
    }

    #[test]
    fn ip10_impact_sorted_deterministically() {
        let mut bb = BundleBuilder::new();
        let zeta = bb.add_fn("zeta", 0, 1, 3);
        let alpha = bb.add_fn("alpha", 1, 5, 7);
        let mid = bb.add_fn("mid", 2, 9, 11);
        let target = bb.add_fn("target", 3, 13, 14);
        bb.add_call(zeta, target, 2, 5);
        bb.add_call(alpha, target, 6, 5);
        bb.add_call(mid, target, 10, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, target)]);
        assert_eq!(impacted_names(&res), vec!["alpha", "mid", "zeta"]);
    }

    #[test]
    fn ip11_multiple_callers_deterministic() {
        let mut bb = BundleBuilder::new();
        let b = bb.add_fn("b", 0, 1, 3);
        let c = bb.add_fn("c", 1, 5, 6);
        let d = bb.add_fn("d", 2, 8, 10);
        bb.add_call(b, c, 2, 5);
        bb.add_call(d, c, 9, 5);
        let bundle = bb.finish();

        let r1 = find_impacted(&bundle, &[ref_new(&bundle, c)]);
        let r2 = find_impacted(&bundle, &[ref_new(&bundle, c)]);
        assert_eq!(r1, r2);
        assert_eq!(impacted_names(&r1), vec!["b", "d"]);
    }

    #[test]
    fn ip12_multiple_call_sites_minimum_line() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 25);
        let b = bb.add_fn("b", 1, 30, 31);
        bb.add_call(a, b, 20, 5);
        bb.add_call(a, b, 5, 9);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, b)]);
        assert_eq!(res.impacted[0].path_to_changed[0].call_site_start_line, 5);
        assert_eq!(res.impacted[0].path_to_changed[0].call_site_start_col, 9);
    }

    #[test]
    fn ip13_two_calls_same_line_minimum_col() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 10);
        let b = bb.add_fn("b", 1, 12, 13);
        bb.add_call(a, b, 5, 10);
        bb.add_call(a, b, 5, 4);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, b)]);
        assert_eq!(res.impacted[0].path_to_changed[0].call_site_start_line, 5);
        assert_eq!(res.impacted[0].path_to_changed[0].call_site_start_col, 4);
    }

    #[test]
    fn ip14_ambiguous_match_in_skipped() {
        let mut bb = BundleBuilder::new();
        let f1 = bb.add_fn("foo", 0, 1, 3);
        let f2 = bb.add_fn("foo", 1, 10, 12);
        let bundle = bb.finish();

        let cref = ChangedFunctionRef {
            fn_name: "foo".into(),
            file: "src/lib.rs".into(),
            start_line: 20, // matches neither start_line exactly, so Step B finds both
            end_line: 22,
            side: DiffSide::New,
        };
        let res = find_impacted(&bundle, &[cref]);
        assert!(res.impacted.is_empty());
        assert_eq!(res.skipped_changed.len(), 1);
        assert_eq!(res.skipped_changed[0].reason, SkippedReason::AmbiguousMatch);
        assert_eq!(
            res.skipped_changed[0].candidates,
            vec![bundle.graph[f1].id.clone(), bundle.graph[f2].id.clone()]
        );
    }

    #[test]
    fn ip15_line_shifted_function_matches() {
        let mut bb = BundleBuilder::new();
        let caller = bb.add_fn("caller", 0, 1, 3);
        let target = bb.add_fn("target", 1, 10, 12);
        bb.add_call(caller, target, 2, 5);
        let bundle = bb.finish();

        let shifted = ChangedFunctionRef {
            fn_name: "target".into(),
            file: "src/lib.rs".into(),
            start_line: 13,
            end_line: 15,
            side: DiffSide::New,
        };
        assert_eq!(
            match_changed_ref(&bundle, &shifted),
            MatchResult::Probable(bundle.graph[target].id.clone())
        );

        let res = find_impacted(&bundle, &[shifted]);
        assert_eq!(impacted_names(&res), vec!["caller"]);
        assert!(res.skipped_changed.is_empty());
    }

    #[test]
    fn ip16_shortest_path_wins() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 5);
        let b = bb.add_fn("b", 1, 7, 9);
        let c = bb.add_fn("c", 2, 11, 12);
        bb.add_call(a, b, 2, 5);
        bb.add_call(b, c, 8, 5);
        bb.add_call(a, c, 4, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, c)]);
        let imp_a = res.impacted.iter().find(|i| i.id.fn_name == "a").unwrap();
        assert_eq!(imp_a.path_to_changed.len(), 1);
        assert_eq!(imp_a.path_to_changed[0].call_site_start_line, 4);
    }

    #[test]
    fn ip17_tie_breaking_smallest_symbol_id() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 5);
        let b = bb.add_fn("b", 1, 7, 8);
        let c = bb.add_fn("c", 2, 10, 11);
        // Call c on an earlier line to confirm path_dest SymbolId wins over call-site line.
        bb.add_call(a, c, 2, 5);
        bb.add_call(a, b, 4, 5);
        let bundle = bb.finish();

        let changed: BTreeSet<NodeIndex> = [b, c].into_iter().collect();
        let (_impacted, pred_map) = run_two_pass_bfs(&bundle, &changed);
        assert_eq!(pred_map[&a].path_dest, b);
        assert_eq!(pred_map[&a].predecessor_node, b);
    }

    #[test]
    fn ip18_multi_level_interleaving_propagates() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 5);
        let b = bb.add_fn("b", 1, 7, 9);
        let c = bb.add_fn("c", 2, 11, 13);
        let d = bb.add_fn("d", 3, 15, 16);
        bb.add_call(a, b, 2, 5);
        bb.add_call(a, c, 2, 5); // same line & col so predecessor SymbolId breaks tie
        bb.add_call(b, d, 8, 5);
        bb.add_call(c, d, 12, 5);
        let bundle = bb.finish();

        let res = find_impacted(&bundle, &[ref_new(&bundle, d)]);
        let imp_a = res.impacted.iter().find(|i| i.id.fn_name == "a").unwrap();
        assert_eq!(imp_a.path_to_changed.len(), 2);
        assert_eq!(imp_a.path_to_changed[0].caller_id, bundle.graph[a].id);
        assert_eq!(imp_a.path_to_changed[1].caller_id, bundle.graph[b].id);
    }

    #[test]
    fn ip19_stale_entry_skipped_correctly() {
        // Construct a graph where `a` can be reached in 1 hop directly from `d`
        // and also in 2 hops via `b` or `c`. Verify Pass 1/Pass 2 always picks dist=1.
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 5);
        let b = bb.add_fn("b", 1, 7, 9);
        let c = bb.add_fn("c", 2, 11, 13);
        let d = bb.add_fn("d", 3, 15, 16);
        bb.add_call(a, c, 2, 5);
        bb.add_call(c, b, 12, 5);
        bb.add_call(b, d, 8, 5);
        bb.add_call(a, d, 4, 5);
        let bundle = bb.finish();

        let changed: BTreeSet<NodeIndex> = [d].into_iter().collect();
        let (impacted, pred_map) = run_two_pass_bfs(&bundle, &changed);
        assert_eq!(pred_map[&a].path_length, 1);
        assert_eq!(pred_map[&a].predecessor_node, d);
        assert_eq!(pred_map[&a].path_dest, d);
        let imp_a = impacted.iter().find(|i| i.id.fn_name == "a").unwrap();
        assert_eq!(imp_a.path_to_changed.len(), 1);
    }

    #[test]
    fn ip20_predecessor_symbolid_tiebreak() {
        let mut bb = BundleBuilder::new();
        let a = bb.add_fn("a", 0, 1, 5);
        let b = bb.add_fn("b", 1, 7, 9);
        let c = bb.add_fn("c", 2, 11, 13);
        let d = bb.add_fn("d", 3, 15, 16);
        // Same distance (2), same path_dest (d), same call-site (2, 5).
        bb.add_call(a, c, 2, 5);
        bb.add_call(a, b, 2, 5);
        bb.add_call(b, d, 8, 5);
        bb.add_call(c, d, 12, 5);
        let bundle = bb.finish();

        let changed: BTreeSet<NodeIndex> = [d].into_iter().collect();
        let (_impacted, pred_map) = run_two_pass_bfs(&bundle, &changed);
        assert_eq!(pred_map[&a].predecessor_node, b);
        assert_eq!(pred_map[&a].path_dest, d);
    }

    // -----------------------------------------------------------------------
    // Additional Step 2d integration & edge-case tests
    // -----------------------------------------------------------------------

    #[test]
    fn deleted_old_side_and_missing_node_skipped() {
        let mut bb = BundleBuilder::new();
        let _a = bb.add_fn("a", 0, 1, 3);
        let bundle = bb.finish();

        let old_deleted = ChangedFunctionRef {
            fn_name: "gone".into(),
            file: "src/lib.rs".into(),
            start_line: 10,
            end_line: 12,
            side: DiffSide::Old,
        };
        let missing_new = ChangedFunctionRef {
            fn_name: "missing".into(),
            file: "src/other.rs".into(),
            start_line: 1,
            end_line: 3,
            side: DiffSide::New,
        };
        let res = find_impacted(&bundle, &[old_deleted, missing_new]);
        assert!(res.impacted.is_empty());
        assert_eq!(res.skipped_changed.len(), 2);
        assert!(
            res.skipped_changed
                .iter()
                .all(|s| s.reason == SkippedReason::FunctionDeletedOrMoved)
        );
    }

    #[test]
    fn multiple_changed_functions_shortest_and_deterministic() {
        let mut bb = BundleBuilder::new();
        let top = bb.add_fn("top", 0, 1, 3);
        let mid = bb.add_fn("mid", 1, 5, 7);
        let leaf = bb.add_fn("leaf", 2, 9, 10);
        let side_caller = bb.add_fn("side_caller", 3, 12, 14);
        bb.add_call(top, mid, 2, 5);
        bb.add_call(mid, leaf, 6, 5);
        bb.add_call(side_caller, leaf, 13, 5);
        let bundle = bb.finish();

        // Both mid and leaf changed: top is 1 hop from mid (not 2 from leaf),
        // side_caller is 1 hop from leaf, and mid/leaf themselves are excluded.
        let res = find_impacted(&bundle, &[ref_new(&bundle, leaf), ref_new(&bundle, mid)]);
        assert_eq!(impacted_names(&res), vec!["side_caller", "top"]);
        let imp_top = res.impacted.iter().find(|i| i.id.fn_name == "top").unwrap();
        assert_eq!(imp_top.path_to_changed.len(), 1);
        assert_eq!(imp_top.path_to_changed[0].call_site_start_line, 2);
    }

    #[test]
    fn end_to_end_build_graph_to_find_impacted() {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        {
            let mut config = repo.config().unwrap();
            config.set_str("user.name", "Test").unwrap();
            config.set_str("user.email", "test@test.com").unwrap();
        }
        let lib_src = "\
fn calculate_price() {}

fn generate_invoice() {
    calculate_price();
}

fn send_payment() {
    generate_invoice();
}

fn unrelated() {
    missing_external();
}
";
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), lib_src).unwrap();
        let mut idx = repo.index().unwrap();
        idx.add_path(std::path::Path::new("src/lib.rs")).unwrap();
        idx.write().unwrap();
        let sig = repo.signature().unwrap();
        let tree = repo.find_tree(idx.write_tree().unwrap()).unwrap();
        repo.commit(Some("HEAD"), &sig, &sig, "init", &tree, &[])
            .unwrap();

        let bundle = build_graph(dir.path(), "HEAD").unwrap();
        let refs = build_changed_refs(
            "src/lib.rs",
            &[ChangedFunction {
                name: "calculate_price".into(),
                start_line: 1,
                end_line: 1,
            }],
            DiffSide::New,
        );
        let res = find_impacted(&bundle, &refs);

        assert_eq!(
            impacted_names(&res),
            vec!["generate_invoice", "send_payment"]
        );
        let send = res
            .impacted
            .iter()
            .find(|i| i.id.fn_name == "send_payment")
            .unwrap();
        assert_eq!(send.path_to_changed.len(), 2);
        assert_eq!(send.path_to_changed[0].caller_id.fn_name, "send_payment");
        assert_eq!(send.path_to_changed[0].call_site_start_line, 8);
        assert_eq!(
            send.path_to_changed[1].caller_id.fn_name,
            "generate_invoice"
        );
        assert_eq!(send.path_to_changed[1].call_site_start_line, 4);
        assert_eq!(res.unresolved_calls.len(), 1);
        assert_eq!(res.unresolved_calls[0].callee_name, "missing_external");
        assert!(res.skipped_changed.is_empty());
    }
}
