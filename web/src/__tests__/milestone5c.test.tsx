import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it } from "vitest";
import { AppShell } from "@/app/layout/AppShell";
import { EvidenceDrawer } from "@/components/evidence/EvidenceDrawer";
import { WorkspaceProvider, useWorkspace } from "@/context/WorkspaceContext";
import { dedupeCaveats, formatRiskScore } from "@/lib/format";
import { getSymbolIdentityKey } from "@/lib/utils";
import { ResultsPage } from "@/pages/ResultsPage";
import type { AnalyzeApiResponse, SymbolIdDto } from "@/types/api";
import { useEffect } from "react";

function makeSymbol(overrides: Partial<SymbolIdDto> = {}): SymbolIdDto {
  return {
    display: "src/lib.rs::target",
    crate_root_file: "src/lib.rs",
    crate_confidence: "Conventional",
    file: "src/lib.rs",
    mod_path: [],
    impl_context: "Free",
    fn_name: "target",
    fn_def_index: 0,
    ...overrides,
  };
}

function makeResponse(
  overrides: Partial<AnalyzeApiResponse> = {},
): AnalyzeApiResponse {
  const leaf = makeSymbol({ display: "src/lib.rs::leaf", fn_name: "leaf" });
  const mid = makeSymbol({
    display: "src/lib.rs::mid",
    fn_name: "mid",
    fn_def_index: 1,
  });
  const top = makeSymbol({
    display: "src/lib.rs::top",
    fn_name: "top",
    fn_def_index: 2,
  });

  return {
    metadata: {
      version: "0.1.0",
      repo_path: "D:/Rust/Projects/Sample",
      base_ref: "HEAD~1",
      target_ref: "HEAD",
      snapshot_ref: "HEAD",
      any_changed_files: true,
      total_changed_functions: 3,
      files_with_function_hits: 2,
    },
    changed_files: [
      {
        old_path: "src/lib.rs",
        new_path: "src/lib.rs",
        status: "Modified",
        old_ranges: [{ start: 1, end: 3 }],
        new_ranges: [{ start: 1, end: 4 }],
        warnings: [],
      },
      {
        old_path: "src/old.rs",
        new_path: "src/new.rs",
        status: "Renamed",
        old_ranges: [{ start: 1, end: 2 }],
        new_ranges: [{ start: 1, end: 2 }],
        warnings: [],
      },
    ],
    changed_functions: [
      { file: "src/lib.rs", name: "leaf", change_kind: "Modified" },
      { file: "src/lib.rs", name: "added_fn", change_kind: "Added" },
      { file: "src/lib.rs", name: "deleted_fn", change_kind: "Deleted" },
    ],
    graph_stats: {
      crate_root_count: 1,
      node_count: 3,
      edge_count: 2,
      unresolved_call_count: 2,
      skipped_change_count: 1,
    },
    matched_changed_functions: [
      {
        file: "src/lib.rs",
        fn_name: "leaf",
        start_line: 1,
        end_line: 4,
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
        callee_name: "read_to_string",
        path_prefix: ["std", "fs"],
        call_kind: "Free",
        call_site: {
          file: "src/lib.rs",
          start_line: 7,
          start_col: 5,
          end_line: 7,
          end_col: 25,
        },
        reason: "UnresolvableImport",
        candidates: [],
      },
      {
        caller: top,
        callee_name: "save",
        path_prefix: [],
        call_kind: "Method",
        call_site: {
          file: "src/lib.rs",
          start_line: 11,
          start_col: 5,
          end_line: 11,
          end_col: 15,
        },
        reason: "ReceiverTypeUnknown",
        candidates: [leaf],
      },
    ],
    skipped_changes: [
      {
        file: "src/lib.rs",
        fn_name: "deleted_fn",
        side: "Old",
        reason: "FunctionDeletedOrMoved",
        candidates: [],
      },
    ],
    module_diagnostics: [],
    risk_assessment: {
      disclaimer:
        "Risk score is a review-priority heuristic, not a probability that the code contains a bug.",
      score: null,
      level: "Unknown",
      data_completeness_pct: 40,
      factors: [
        {
          kind: "DependencyFanOut",
          nature: "MeasuredFact",
          status: "Unavailable",
          base_weight: 35,
          normalized_score: null,
          weighted_contribution: null,
          explanation: "Unavailable fan-out",
          evidence: [{ type: "Unavailable", reason: "Not measurable" }],
        },
        {
          kind: "CodeChurn",
          nature: "MeasuredFact",
          status: "Partial",
          base_weight: 25,
          normalized_score: null,
          weighted_contribution: null,
          explanation: "Partial churn",
          evidence: [],
        },
      ],
      summary_facts: {
        matched_changed_function_count: 1,
        changed_file_count: 2,
        unique_impacted_function_count: 2,
        max_impact_depth: 2,
        unresolved_call_count: 2,
        skipped_change_count: 1,
      },
      caveats: ["Shared caveat", "Risk-only caveat"],
    },
    caveats: ["Top-level caveat", "Shared caveat"],
    ...overrides,
  };
}

function SeededResults({ response }: { response: AnalyzeApiResponse }) {
  function Seeder() {
    const { recordSuccess } = useWorkspace();
    useEffect(() => {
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
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);
    return null;
  }

  const queryClient = new QueryClient({
    defaultOptions: {
      queries: { retry: false },
    },
  });

  return (
    <QueryClientProvider client={queryClient}>
      <MemoryRouter>
        <WorkspaceProvider>
          <Seeder />
          <Routes>
            <Route element={<AppShell />}>
              <Route index element={<ResultsPage />} />
            </Route>
          </Routes>
        </WorkspaceProvider>
      </MemoryRouter>
    </QueryClientProvider>
  );
}

describe("Milestone 5c — data correctness & UI", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("getSymbolIdentityKey distinguishes symbols sharing the same display text", () => {
    const a = makeSymbol({ display: "src/lib.rs::save", fn_def_index: 0 });
    const b = makeSymbol({ display: "src/lib.rs::save", fn_def_index: 1 });
    const c = makeSymbol({
      display: "src/lib.rs::save",
      crate_root_file: "src/other.rs",
    });

    expect(getSymbolIdentityKey(a)).not.toBe(getSymbolIdentityKey(b));
    expect(getSymbolIdentityKey(a)).not.toBe(getSymbolIdentityKey(c));
  });

  it("dedupeCaveats preserves order and removes duplicates", () => {
    expect(
      dedupeCaveats(["A", "B", "A"], ["B", "C", "A"]),
    ).toEqual(["A", "B", "C"]);
  });

  it("formats null risk score as Unknown, never 0", () => {
    expect(formatRiskScore(null)).toBe("Unknown");
    expect(formatRiskScore(0)).toBe("0/100");
  });

  it("renders changed file/function classifications, Unknown/Unavailable/Partial, and deduped caveats", async () => {
    render(<SeededResults response={makeResponse()} />);

    expect(await screen.findByText("src/old.rs → src/new.rs")).toBeInTheDocument();
    expect(screen.getAllByText("Added").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Modified").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Deleted").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Renamed").length).toBeGreaterThan(0);

    // Unknown/Unavailable/Partial never displayed as 0/100
    expect(screen.getAllByText("Unknown").length).toBeGreaterThan(0);
    expect(screen.getByText("Unavailable")).toBeInTheDocument();
    expect(screen.getByText("Partial")).toBeInTheDocument();
    expect(screen.getAllByText("N/A").length).toBeGreaterThan(0);

    // Deduplicated caveats appear once each
    expect(screen.getAllByText("Shared caveat")).toHaveLength(1);
    expect(screen.getByText("Top-level caveat")).toBeInTheDocument();
    expect(screen.getByText("Risk-only caveat")).toBeInTheDocument();
  });

  it("shows prominent unresolved warning when zero resolved impacts exist", async () => {
    const resp = makeResponse({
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
    render(<SeededResults response={resp} />);

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(/3,302 unresolved call\(s\) were not traversed/);
    expect(alert).toHaveTextContent(
      /Zero resolved impacts is NOT proof that no code is affected/,
    );
    expect(alert).toHaveTextContent(/not a guarantee of safety/);
  });

  it("opens EvidenceDrawer on indirect impact click and preserves caller-to-callee order", async () => {
    render(<SeededResults response={makeResponse()} />);

    fireEvent.click(
      await screen.findByRole("tab", { name: /Indirect Impacts/i }),
    );
    fireEvent.click(await screen.findByText("src/lib.rs::top"));

    const dialog = await screen.findByRole("dialog", {
      name: "Impact Evidence",
    });
    expect(dialog).toHaveTextContent("Indirect Impact (2 hops)");
    expect(dialog).toHaveTextContent("Step 1 · Impacted Function");
    expect(dialog).toHaveTextContent("src/lib.rs:10:5");
    expect(dialog).toHaveTextContent("Step 2 · Direct Caller of Change");
    expect(dialog).toHaveTextContent("src/lib.rs:6:5");
    expect(dialog).toHaveTextContent(/Raw source code snippets are not returned/);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(
      screen.queryByRole("dialog", { name: "Impact Evidence" }),
    ).not.toBeInTheDocument();
  });

  it("filters unresolved calls by reason and displays candidates in EvidenceDrawer", async () => {
    render(<SeededResults response={makeResponse()} />);

    fireEvent.click(
      await screen.findByRole("tab", { name: /Unresolved Calls/i }),
    );

    const reasonSelect = await screen.findByLabelText(
      "Filter unresolved calls by reason",
    );
    fireEvent.change(reasonSelect, {
      target: { value: "ReceiverTypeUnknown" },
    });

    expect(screen.getByText("save")).toBeInTheDocument();
    expect(screen.queryByText("std::fs::read_to_string")).not.toBeInTheDocument();

    fireEvent.click(screen.getByText("save"));
    const dialog = await screen.findByRole("dialog", {
      name: "Unresolved Call Evidence",
    });
    expect(within(dialog).getByText("Candidate Symbols (1)")).toBeInTheDocument();
    expect(within(dialog).getByText("src/lib.rs::leaf")).toBeInTheDocument();
  });

  it("EvidenceDrawer handles skipped change evidence cleanly", () => {
    let closed = false;
    render(
      <EvidenceDrawer
        evidence={{
          kind: "skipped",
          item: {
            file: "math.rs",
            fn_name: "multiply",
            side: "New",
            reason: "CrateNotDiscovered",
            candidates: [],
          },
        }}
        onClose={() => {
          closed = true;
        }}
      />,
    );

    expect(screen.getByText("CrateNotDiscovered")).toBeInTheDocument();
    expect(screen.getByText("multiply")).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText("Close evidence drawer"));
    expect(closed).toBe(true);
  });
});
