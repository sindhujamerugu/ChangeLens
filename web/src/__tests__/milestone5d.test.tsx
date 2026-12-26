import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { useEffect } from "react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { AppShell } from "@/app/layout/AppShell";
import { WorkspaceProvider, useWorkspace } from "@/context/WorkspaceContext";
import {
  buildFullDependencyGraph,
  buildImpactGraph,
  classifyIsolatedChanged,
  classifyUnresolvedCall,
  computeNodeRelations,
  generateExplorerInsights,
  makeSymbolNodeId,
  MAX_UNRESOLVED_GRAPH_NODES,
  MULTI_TARGET_SINK_ID,
} from "@/lib/graph-builder";
import { ExplorerPage } from "@/pages/ExplorerPage";
import type { AnalyzeApiResponse, SymbolIdDto } from "@/types/api";

beforeAll(() => {
  if (typeof globalThis.ResizeObserver === "undefined") {
    globalThis.ResizeObserver = class {
      observe() { }
      unobserve() { }
      disconnect() { }
    };
  }
});

function sym(overrides: Partial<SymbolIdDto> = {}): SymbolIdDto {
  return {
    display: "src/lib.rs::leaf",
    crate_root_file: "src/lib.rs",
    crate_confidence: "Conventional",
    file: "src/lib.rs",
    mod_path: [],
    impl_context: "Free",
    fn_name: "leaf",
    fn_def_index: 0,
    ...overrides,
  };
}

const DEFAULT_FILTERS = {
  showChanged: true,
  showDirect: true,
  showIndirect: true,
  showUnresolved: false,
  searchQuery: "",
};

function makeBaseResponse(
  overrides: Partial<AnalyzeApiResponse> = {},
): AnalyzeApiResponse {
  const leaf = sym({ display: "src/lib.rs::leaf", fn_name: "leaf", fn_def_index: 0 });
  const mid = sym({ display: "src/lib.rs::mid", fn_name: "mid", fn_def_index: 1 });
  const top = sym({ display: "src/lib.rs::top", fn_name: "top", fn_def_index: 2 });

  return {
    metadata: {
      version: "0.1.0",
      repo_path: "D:/Rust/Projects/Sample",
      base_ref: "HEAD~1",
      target_ref: "HEAD",
      snapshot_ref: "HEAD",
      any_changed_files: true,
      total_changed_functions: 1,
      files_with_function_hits: 1,
    },
    changed_files: [],
    changed_functions: [],
    graph_stats: {
      crate_root_count: 1,
      node_count: 3,
      edge_count: 2,
      unresolved_call_count: 1,
      skipped_change_count: 0,
    },
    matched_changed_functions: [
      {
        file: "src/lib.rs",
        fn_name: "leaf",
        start_line: 1,
        end_line: 3,
        ownership: "Owned",
        match_status: "Confirmed",
        matched_symbol: leaf,
        candidates: [],
      },
    ],
    directly_impacted: [
      {
        symbol: mid,
        start_line: 5,
        end_line: 7,
        hop_distance: 1,
        path_to_changed: [
          {
            caller: mid,
            call_site: {
              file: "src/lib.rs",
              start_line: 6,
              start_col: 5,
              end_line: 6,
              end_col: 11,
            },
          },
        ],
      },
    ],
    indirectly_impacted: [
      {
        symbol: top,
        start_line: 9,
        end_line: 11,
        hop_distance: 2,
        path_to_changed: [
          {
            caller: top,
            call_site: {
              file: "src/lib.rs",
              start_line: 10,
              start_col: 5,
              end_line: 10,
              end_col: 10,
            },
          },
          {
            caller: mid,
            call_site: {
              file: "src/lib.rs",
              start_line: 6,
              start_col: 5,
              end_line: 6,
              end_col: 11,
            },
          },
        ],
      },
    ],
    unresolved_calls: [
      {
        caller: mid,
        callee_name: "external_call",
        path_prefix: ["ext"],
        call_kind: "Free",
        call_site: {
          file: "src/lib.rs",
          start_line: 7,
          start_col: 5,
          end_line: 7,
          end_col: 20,
        },
        reason: "UnresolvableImport",
        candidates: [],
      },
    ],
    skipped_changes: [],
    module_diagnostics: [],
    risk_assessment: null,
    caveats: [],
    ...overrides,
  };
}

function renderExplorer(response: AnalyzeApiResponse | null) {
  function Seeder() {
    const { recordSuccess } = useWorkspace();
    useEffect(() => {
      if (response) {
        recordSuccess(
          {
            repo_path: response.metadata.repo_path,
            base_ref: response.metadata.base_ref,
            target_ref: response.metadata.target_ref,
            include_graph: response.graph_stats !== null,
            include_risk: response.risk_assessment !== null,
          },
          response,
        );
      }
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);
    return null;
  }

  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter>
        <WorkspaceProvider>
          <Seeder />
          <Routes>
            <Route element={<AppShell />}>
              <Route index element={<ExplorerPage />} />
            </Route>
          </Routes>
        </WorkspaceProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Milestone 5d — graph-builder correctness", () => {
  it("avoids collisions when distinct symbols share the same display text", () => {
    const s1 = sym({ display: "src/lib.rs::save", fn_name: "save", fn_def_index: 0 });
    const s2 = sym({ display: "src/lib.rs::save", fn_name: "save", fn_def_index: 1 });
    const resp = makeBaseResponse({
      matched_changed_functions: [
        {
          file: "src/lib.rs",
          fn_name: "save",
          start_line: 1,
          end_line: 2,
          ownership: "Owned",
          match_status: "Confirmed",
          matched_symbol: s1,
          candidates: [],
        },
        {
          file: "src/lib.rs",
          fn_name: "save",
          start_line: 4,
          end_line: 5,
          ownership: "Owned",
          match_status: "Probable",
          matched_symbol: s2,
          candidates: [],
        },
      ],
      directly_impacted: [],
      indirectly_impacted: [],
      unresolved_calls: [],
    });

    const g = buildImpactGraph(resp, DEFAULT_FILTERS);
    expect(g.validTargetCount).toBe(2);
    expect(g.nodes.map((n) => n.id)).toContain(makeSymbolNodeId(s1));
    expect(g.nodes.map((n) => n.id)).toContain(makeSymbolNodeId(s2));
    expect(makeSymbolNodeId(s1)).not.toBe(makeSymbolNodeId(s2));
  });

  it("constructs direct and indirect caller-to-callee edges for a single valid target", () => {
    const resp = makeBaseResponse();
    const g = buildImpactGraph(resp, DEFAULT_FILTERS);

    const leafId = makeSymbolNodeId(resp.matched_changed_functions[0].matched_symbol!);
    const midId = makeSymbolNodeId(resp.directly_impacted[0].symbol);
    const topId = makeSymbolNodeId(resp.indirectly_impacted[0].symbol);

    expect(g.validTargetCount).toBe(1);
    expect(g.usesMultiTargetSink).toBe(false);
    expect(g.resolvedEdgeCount).toBe(2);
    expect(g.unresolvedEdgeCount).toBe(0);

    // Caller -> Callee: top -> mid -> leaf
    expect(g.edges.some((e) => e.source === topId && e.target === midId)).toBe(true);
    expect(g.edges.some((e) => e.source === midId && e.target === leafId)).toBe(true);
    expect(g.edges.some((e) => e.source === leafId)).toBe(false);
    // Every resolved edge carries a directional arrowhead marker
    expect(g.edges.every((e) => Boolean(e.markerEnd))).toBe(true);

    // RL layout places Changed on the LEFT, Direct middle, Indirect RIGHT
    // while keeping edge.source = caller and edge.target = callee.
    const leafNode = g.nodes.find((n) => n.id === leafId)!;
    const midNode = g.nodes.find((n) => n.id === midId)!;
    const topNode = g.nodes.find((n) => n.id === topId)!;
    expect(leafNode.position.x).toBeLessThan(midNode.position.x);
    expect(midNode.position.x).toBeLessThan(topNode.position.x);
  });

  it("computes direct callers, indirect callers, callees, and outgoing unresolved calls accurately", () => {
    const resp = makeBaseResponse();
    const g = buildImpactGraph(resp, DEFAULT_FILTERS);
    const leafNode = g.nodes.find(
      (n) => n.id === makeSymbolNodeId(resp.matched_changed_functions[0].matched_symbol!),
    )!;
    const midNode = g.nodes.find(
      (n) => n.id === makeSymbolNodeId(resp.directly_impacted[0].symbol),
    )!;

    const leafRel = computeNodeRelations(leafNode, g.nodes, g.edges, resp);
    expect(leafRel.directCallers.map((r) => r.node.data.label)).toEqual(["mid"]);
    expect(leafRel.indirectCallers.map((r) => r.node.data.label)).toEqual(["top"]);
    expect(leafRel.directCallees).toHaveLength(0);

    const midRel = computeNodeRelations(midNode, g.nodes, g.edges, resp);
    expect(midRel.directCallers.map((r) => r.node.data.label)).toEqual(["top"]);
    expect(midRel.directCallees.map((r) => r.node.data.label)).toEqual(["leaf"]);
    expect(midRel.unresolvedFromCaller).toHaveLength(1);
    expect(midRel.unresolvedFromCaller[0].callee_name).toBe("external_call");
  });

  it("generates fact-backed insights strictly from API data", () => {
    const resp = makeBaseResponse({
      skipped_changes: [
        {
          file: "src/old.rs",
          fn_name: "removed",
          side: "Old",
          reason: "FunctionDeletedOrMoved",
          candidates: [],
        },
      ],
      graph_stats: {
        crate_root_count: 1,
        node_count: 3,
        edge_count: 2,
        unresolved_call_count: 1,
        skipped_change_count: 1,
      },
    });
    const g = buildImpactGraph(resp, DEFAULT_FILTERS);
    const insights = generateExplorerInsights(resp, g);
    const titles = insights.map((i) => i.title);
    expect(titles.some((t) => t.includes("1 confirmed direct caller"))).toBe(true);
    expect(titles.some((t) => t.includes("1 indirect dependency path"))).toBe(true);
    expect(titles.some((t) => t.includes("1 unresolved call excluded"))).toBe(true);
    expect(titles.some((t) => t.includes("1 skipped change"))).toBe(true);
  });

  it("lays out isolated nodes in a grid below connected paths and supports hideIsolated", () => {
    const leaf = sym({ display: "src/lib.rs::leaf", fn_name: "leaf", fn_def_index: 0 });
    const mid = sym({ display: "src/lib.rs::mid", fn_name: "mid", fn_def_index: 1 });
    const extras = Array.from({ length: 12 }, (_, i) =>
      sym({ display: `src/lib.rs::extra_${i}`, fn_name: `extra_${i}`, fn_def_index: 10 + i }),
    );
    const resp = makeBaseResponse({
      matched_changed_functions: [leaf, ...extras].map((s, idx) => ({
        file: "src/lib.rs",
        fn_name: s.fn_name,
        start_line: idx + 1,
        end_line: idx + 2,
        ownership: "Owned" as const,
        match_status: "Confirmed" as const,
        matched_symbol: s,
        candidates: [],
      })),
      indirectly_impacted: [],
      unresolved_calls: [],
    });

    const full = buildImpactGraph(resp, DEFAULT_FILTERS);
    expect(full.isolatedNodeCount).toBe(13); // leaf + 12 extras (mid connects to multi-target sink)
    const midNode = full.nodes.find((n) => n.id === makeSymbolNodeId(mid))!;
    const minIsolatedY = Math.min(
      ...full.nodes
        .filter((n) => n.data.label.startsWith("extra_"))
        .map((n) => n.position.y),
    );
    expect(minIsolatedY).toBeGreaterThan(midNode.position.y);

    const pathsOnly = buildImpactGraph(resp, {
      ...DEFAULT_FILTERS,
      hideIsolated: true,
    });
    expect(pathsOnly.nodes).toHaveLength(2); // mid -> Matched Change Set sink
    expect(pathsOnly.edges).toHaveLength(1);
  });

  it("uses neutral Matched Change Set sink when multiple valid targets exist and ignores Ambiguous/NotFound", () => {
    const leaf = sym({ display: "src/lib.rs::leaf", fn_name: "leaf", fn_def_index: 0 });
    const other = sym({ display: "src/lib.rs::other", fn_name: "other", fn_def_index: 3 });
    const mid = sym({ display: "src/lib.rs::mid", fn_name: "mid", fn_def_index: 1 });

    const resp = makeBaseResponse({
      matched_changed_functions: [
        {
          file: "src/lib.rs",
          fn_name: "leaf",
          start_line: 1,
          end_line: 2,
          ownership: "Owned",
          match_status: "Confirmed",
          matched_symbol: leaf,
          candidates: [],
        },
        {
          file: "src/lib.rs",
          fn_name: "other",
          start_line: 12,
          end_line: 13,
          ownership: "Owned",
          match_status: "Probable",
          matched_symbol: other,
          candidates: [],
        },
        {
          file: "src/lib.rs",
          fn_name: "amb",
          start_line: 20,
          end_line: 21,
          ownership: "Owned",
          match_status: "Ambiguous",
          matched_symbol: null,
          candidates: [leaf, other],
        },
        {
          file: "src/lib.rs",
          fn_name: "missing",
          start_line: 30,
          end_line: 31,
          ownership: "Owned",
          match_status: "NotFound",
          matched_symbol: null,
          candidates: [],
        },
      ],
      indirectly_impacted: [],
    });

    const g = buildImpactGraph(resp, DEFAULT_FILTERS);
    expect(g.validTargetCount).toBe(2);
    expect(g.usesMultiTargetSink).toBe(true);
    expect(g.nodes.some((n) => n.id === MULTI_TARGET_SINK_ID)).toBe(true);

    const midId = makeSymbolNodeId(mid);
    const leafId = makeSymbolNodeId(leaf);
    const otherId = makeSymbolNodeId(other);

    // Must connect to neutral sink, never guess leaf or other.
    expect(
      g.edges.some(
        (e) =>
          e.source === midId &&
          e.target === MULTI_TARGET_SINK_ID &&
          e.data?.edgeKind === "multi-target-sink",
      ),
    ).toBe(true);
    expect(g.edges.some((e) => e.source === midId && e.target === leafId)).toBe(false);
    expect(g.edges.some((e) => e.source === midId && e.target === otherId)).toBe(false);
  });

  it("keeps unresolved calls separate and caps canvas unresolved nodes", () => {
    const mid = sym({ display: "src/lib.rs::mid", fn_name: "mid", fn_def_index: 1 });
    const manyUnresolved = Array.from({ length: MAX_UNRESOLVED_GRAPH_NODES + 10 }, (_, i) => ({
      caller: mid,
      callee_name: `ext_${i}`,
      path_prefix: [],
      call_kind: "Free" as const,
      call_site: {
        file: "src/lib.rs",
        start_line: 100 + i,
        start_col: 1,
        end_line: 100 + i,
        end_col: 10,
      },
      reason: "UnresolvableImport",
      candidates: [],
    }));
    const resp = makeBaseResponse({ unresolved_calls: manyUnresolved });

    const withoutUnresolved = buildImpactGraph(resp, DEFAULT_FILTERS);
    expect(withoutUnresolved.unresolvedEdgeCount).toBe(0);

    const withUnresolved = buildImpactGraph(resp, {
      ...DEFAULT_FILTERS,
      showUnresolved: true,
    });
    expect(withUnresolved.unresolvedEdgeCount).toBe(MAX_UNRESOLVED_GRAPH_NODES);
    expect(withUnresolved.truncatedUnresolvedCount).toBe(10);
    expect(
      withUnresolved.edges
        .filter((e) => e.data?.edgeKind === "unresolved")
        .every((e) => e.data?.label === "unresolved · not traversed"),
    ).toBe(true);
  });

  it("handles missing graph_stats, zero valid targets, and search/category filtering", () => {
    const noGraph = buildImpactGraph(makeBaseResponse({ graph_stats: null }), DEFAULT_FILTERS);
    expect(noGraph.hasGraphData).toBe(false);
    expect(noGraph.nodes).toHaveLength(0);

    // Zero valid targets: no fabricated sink edge
    const noTargets = buildImpactGraph(
      makeBaseResponse({ matched_changed_functions: [], indirectly_impacted: [] }),
      DEFAULT_FILTERS,
    );
    expect(noTargets.edges).toHaveLength(0);

    // Search dims non-matching nodes instead of inventing connections
    const searched = buildImpactGraph(makeBaseResponse(), {
      ...DEFAULT_FILTERS,
      searchQuery: "top",
    });
    const topNode = searched.nodes.find((n) => n.data.label === "top");
    const leafNode = searched.nodes.find((n) => n.data.label === "leaf");
    expect(topNode?.data.dimmed).toBe(false);
    expect(leafNode?.data.dimmed).toBe(true);

    // Category filter hides direct nodes and drops dangling edges
    const filtered = buildImpactGraph(makeBaseResponse(), {
      ...DEFAULT_FILTERS,
      showDirect: false,
      showIndirect: false,
    });
    expect(filtered.nodes.every((n) => n.data.category === "changed")).toBe(true);
    expect(filtered.edges).toHaveLength(0);
  });
});

describe("Milestone 5d — ExplorerPage UI", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("shows honest empty state when no analysis is loaded", () => {
    renderExplorer(null);
    expect(screen.getByText("Dependency Explorer")).toBeInTheDocument();
    expect(screen.getByText(/never displays mock graphs/i)).toBeInTheDocument();
  });

  it("handles zero resolved impacts with unresolved calls honestly and opens EvidenceDrawer from Unresolved Calls view", async () => {
    const resp = makeBaseResponse({
      directly_impacted: [],
      indirectly_impacted: [],
      graph_stats: {
        crate_root_count: 1,
        node_count: 411,
        edge_count: 245,
        unresolved_call_count: 3302,
        skipped_change_count: 1,
      },
    });
    renderExplorer(resp);

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("No resolved dependency paths exist in this analysis");
    expect(alert).toHaveTextContent("3,302 unresolved call(s) were not traversed");
    expect(alert).toHaveTextContent("no dependency edges have been invented");

    // Switch to Unresolved Calls view and open EvidenceDrawer
    fireEvent.click(screen.getByRole("tab", { name: /Unresolved Calls/i }));
    fireEvent.click(await screen.findByText("ext::external_call"));
    const dialog = await screen.findByRole("dialog", {
      name: "Unresolved Call Evidence",
    });
    expect(dialog).toHaveTextContent("UnresolvableImport");
    expect(dialog).toHaveTextContent("src/lib.rs:7:5");
  });

  it("supports three visualization modes, RL legend, isolated toggle, metrics, insights, and toolbar controls", async () => {
    const leaf = sym({ display: "src/lib.rs::leaf", fn_name: "leaf", fn_def_index: 0 });
    const extras = Array.from({ length: 4 }, (_, i) =>
      sym({ display: `src/lib.rs::extra_${i}`, fn_name: `extra_${i}`, fn_def_index: 10 + i }),
    );
    const resp = makeBaseResponse({
      matched_changed_functions: [leaf, ...extras].map((s, idx) => ({
        file: "src/lib.rs",
        fn_name: s.fn_name,
        start_line: idx + 1,
        end_line: idx + 2,
        ownership: "Owned" as const,
        match_status: "Confirmed" as const,
        matched_symbol: s,
        candidates: [],
      })),
      indirectly_impacted: [],
      unresolved_calls: [],
      graph_stats: {
        crate_root_count: 1,
        node_count: 6,
        edge_count: 1,
        unresolved_call_count: 0,
        skipped_change_count: 0,
      },
    });

    renderExplorer(resp);

    // Legend clearly explains visual propagation vs caller->callee arrows
    expect(await screen.findByText("Change → Impact")).toBeInTheDocument();
    expect(screen.getByText("Arrows: Caller → callee")).toBeInTheDocument();
    expect(screen.getByText("Multi-target sink")).toBeInTheDocument();

    // Default Impact Paths view hides the 5 isolated changed targets
    const showIsolated = screen.getByRole("button", { name: "Show isolated (5)" });
    expect(showIsolated).toHaveAttribute("aria-pressed", "true");

    // Switching to Full Dependency & toggling Show isolated reveals all 5
    fireEvent.click(screen.getByRole("tab", { name: /Full Dependency/i }));
    fireEvent.click(await screen.findByRole("button", { name: "Show isolated (5)" }));
    const hideIsolated = await screen.findByRole("button", {
      name: "Hide isolated (5)",
    });
    expect(hideIsolated).toHaveAttribute("aria-pressed", "false");

    // Metric cards & Insights reflect actual API counts
    expect(screen.getByText("Changed Functions")).toBeInTheDocument();
    expect(screen.getByText("Key Insights")).toBeInTheDocument();
    expect(
      screen.getByText("5 isolated changed functions"),
    ).toBeInTheDocument();

    // Isolated Nodes tab lists all isolated changed functions with reasons
    fireEvent.click(screen.getByRole("tab", { name: /Isolated Nodes/i }));
    expect(
      await screen.findByText(/isolated changed functions — still tracked and analyzed/i),
    ).toBeInTheDocument();

    // Switch back to graph mode for fullscreen & toolbar checks
    fireEvent.click(screen.getByRole("tab", { name: /Impact Paths/i }));

    // Fullscreen toggle enters & exits cleanly via button and Escape
    fireEvent.click(screen.getByRole("button", { name: "Fullscreen graph" }));
    expect(screen.getByText("Fullscreen Dependency Canvas")).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(
      screen.queryByText("Fullscreen Dependency Canvas"),
    ).not.toBeInTheDocument();

    // Toolbar actions execute cleanly
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    fireEvent.click(screen.getByRole("button", { name: "Zoom out" }));
    fireEvent.click(screen.getByRole("button", { name: "Fit to screen" }));
    fireEvent.click(screen.getByRole("button", { name: "Reset layout" }));
  });

  it("uses resolved_edges in Full Dependency Graph and classifies isolated & unresolved items accurately", () => {
    const mainSym = sym({
      display: "src/main.rs::main",
      file: "src/main.rs",
      mod_path: [],
      fn_name: "main",
      fn_def_index: 0,
    });
    const workerSym = sym({
      display: "src/main.rs::worker",
      file: "src/main.rs",
      mod_path: [],
      fn_name: "worker",
      fn_def_index: 1,
    });
    const testSym = sym({
      display: "src/main.rs::tests::checks_worker",
      file: "src/main.rs",
      mod_path: ["tests"],
      fn_name: "checks_worker",
      fn_def_index: 2,
    });

    const resp = makeBaseResponse({
      matched_changed_functions: [mainSym, workerSym, testSym].map((s, idx) => ({
        file: s.file,
        fn_name: s.fn_name,
        start_line: idx * 5 + 1,
        end_line: idx * 5 + 4,
        ownership: "Owned" as const,
        match_status: "Confirmed" as const,
        matched_symbol: s,
        candidates: [],
      })),
      directly_impacted: [],
      indirectly_impacted: [],
      resolved_edges: [
        {
          caller: mainSym,
          callee: workerSym,
          call_site: {
            file: "src/main.rs",
            start_line: 2,
            start_col: 5,
            end_line: 2,
            end_col: 13,
          },
          resolution_method: "UnambiguousFreeCall",
        },
      ],
      unresolved_calls: [
        {
          caller: workerSym,
          callee_name: "unwrap",
          path_prefix: [],
          call_kind: "Method",
          call_site: { file: "src/main.rs", start_line: 7, start_col: 5, end_line: 7, end_col: 15 },
          reason: "ReceiverTypeUnknown",
          candidates: [],
        },
        {
          caller: workerSym,
          callee_name: "new",
          path_prefix: ["Vec"],
          call_kind: "Free",
          call_site: { file: "src/main.rs", start_line: 8, start_col: 5, end_line: 8, end_col: 15 },
          reason: "UnanchoredQualifiedPath",
          candidates: [],
        },
        {
          caller: workerSym,
          callee_name: "build_graph",
          path_prefix: ["graph"],
          call_kind: "Free",
          call_site: { file: "src/main.rs", start_line: 9, start_col: 5, end_line: 9, end_col: 25 },
          reason: "UnanchoredQualifiedPath",
          candidates: [],
        },
      ],
    });

    const full = buildFullDependencyGraph(resp, {
      ...DEFAULT_FILTERS,
      hideIsolated: true,
    });
    expect(full.usesFullResolvedEdges).toBe(true);
    expect(full.resolvedEdgeCount).toBe(1);
    expect(full.nodes.map((n) => n.data.label).sort()).toEqual(["main", "worker"]);
    expect(full.edges[0].source).toBe(makeSymbolNodeId(mainSym));
    expect(full.edges[0].target).toBe(makeSymbolNodeId(workerSym));

    const isolated = classifyIsolatedChanged(resp);
    const byName = Object.fromEntries(isolated.map((i) => [i.matched.fn_name, i.reason]));
    expect(byName.main).toBe("entry-point");
    expect(byName.worker).toBe("callers-also-changed");
    expect(byName.checks_worker).toBe("test-function");

    expect(classifyUnresolvedCall(resp.unresolved_calls[0])).toBe(
      "Method Call (Receiver Unknown)",
    );
    expect(classifyUnresolvedCall(resp.unresolved_calls[1])).toBe(
      "Std / External Qualified",
    );
    expect(classifyUnresolvedCall(resp.unresolved_calls[2])).toBe(
      "Internal / Type Qualified",
    );
  });
});
