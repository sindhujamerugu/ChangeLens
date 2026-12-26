import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { useEffect } from "react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { AppShell } from "@/app/layout/AppShell";
import { WorkspaceProvider, useWorkspace } from "@/context/WorkspaceContext";
import { riskLevelTone } from "@/lib/format";
import { RiskPage } from "@/pages/RiskPage";
import type { AnalyzeApiResponse } from "@/types/api";

beforeAll(() => {
  if (typeof globalThis.ResizeObserver === "undefined") {
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    };
  }
});

function makeRiskResponse(
  overrides: Partial<AnalyzeApiResponse> = {},
): AnalyzeApiResponse {
  return {
    metadata: {
      version: "0.1.0",
      repo_path: "D:/Rust/Projects/ChangeLens",
      base_ref: "5670757",
      target_ref: "d08f52a",
      snapshot_ref: "d08f52a",
      any_changed_files: true,
      total_changed_functions: 81,
      files_with_function_hits: 4,
    },
    changed_files: [],
    changed_functions: [],
    graph_stats: {
      crate_root_count: 1,
      node_count: 411,
      edge_count: 245,
      unresolved_call_count: 3302,
      skipped_change_count: 1,
    },
    matched_changed_functions: [],
    directly_impacted: [],
    indirectly_impacted: [],
    unresolved_calls: [],
    skipped_changes: [],
    module_diagnostics: [],
    risk_assessment: {
      disclaimer:
        "Risk score is a review-priority heuristic, not a probability that the code contains a bug.",
      score: 8,
      level: "Low",
      data_completeness_pct: 100,
      factors: [
        {
          kind: "DependencyFanOut",
          nature: "MeasuredFact",
          status: "Available",
          base_weight: 35,
          normalized_score: 0,
          weighted_contribution: 0,
          explanation: "0 unique impacted callers.",
          evidence: [
            {
              type: "FanOut",
              unique_impacted_count: 0,
              direct_impacted_count: 0,
              indirect_impacted_count: 0,
            },
          ],
        },
        {
          kind: "ImpactDepth",
          nature: "MeasuredFact",
          status: "Available",
          base_weight: 25,
          normalized_score: 0,
          weighted_contribution: 0,
          explanation: "Max depth 0.",
          evidence: [
            {
              type: "Depth",
              max_impact_depth: 0,
              witness_caller: null,
              witness_path: [],
            },
          ],
        },
        {
          kind: "CodeChurn",
          nature: "MeasuredFact",
          status: "Available",
          base_weight: 25,
          normalized_score: 10,
          weighted_contribution: 3,
          explanation: "Max 2 commits in 90 days.",
          evidence: [
            {
              type: "FileChurn",
              file: "src/main.rs",
              distinct_commit_count: 2,
              window_days: 90,
              commits_inspected: 6,
              truncated: false,
              churn_status: "Complete",
            },
          ],
        },
        {
          kind: "TestProtection",
          nature: "Heuristic",
          status: "Available",
          base_weight: 15,
          normalized_score: 30,
          weighted_contribution: 5,
          explanation: "Inline tests detected only.",
          evidence: [
            {
              type: "TestProtection",
              has_inline_tests: true,
              associated_integration_test_files: [],
              repo_has_tests: true,
              disclaimer:
                "Static test presence does not establish execution or coverage.",
            },
          ],
        },
      ],
      summary_facts: {
        matched_changed_function_count: 81,
        changed_file_count: 4,
        unique_impacted_function_count: 0,
        max_impact_depth: 0,
        unresolved_call_count: 3302,
        skipped_change_count: 1,
      },
      caveats: ["Shared caveat", "Risk caveat"],
    },
    caveats: ["Shared caveat", "Top caveat"],
    ...overrides,
  };
}

function renderRisk(response: AnalyzeApiResponse | null) {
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
              <Route index element={<RiskPage />} />
            </Route>
          </Routes>
        </WorkspaceProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Milestone 5e — Risk Intelligence", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("renders Low risk alongside prominent unresolved-call warning, all 4 factors, completeness explanation, and test disclaimer", async () => {
    renderRisk(makeRiskResponse());

    expect(await screen.findByText("8/100")).toBeInTheDocument();
    expect(screen.getAllByText("Low").length).toBeGreaterThan(0);

    // Mandatory unresolved-call warning remains prominent even when risk is Low
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent(
      /3,302 unresolved call\(s\) were not traversed/,
    );
    expect(alert).toHaveTextContent(
      /Zero resolved impacts does NOT prove no code is affected/,
    );

    // All four factors present
    expect(screen.getByText("Dependency Fan-Out")).toBeInTheDocument();
    expect(screen.getByText("Impact Depth")).toBeInTheDocument();
    expect(screen.getByText("Code Churn")).toBeInTheDocument();
    expect(screen.getByText("Test Protection (Heuristic)")).toBeInTheDocument();

    // Completeness explanation (split across <strong>/<code> nodes)
    expect(document.body.textContent).toMatch(
      /data_completeness_pct measures only whether the four scoring factors had complete evidence\. It does NOT measure the percentage of repository code analyzed/i,
    );

    // Test protection disclaimer
    expect(
      screen.getByText(
        "Static test presence does not establish execution or coverage.",
      ),
    ).toBeInTheDocument();

    // Deduplicated caveats
    expect(screen.getAllByText("Shared caveat")).toHaveLength(1);
    expect(screen.getByText("Top caveat")).toBeInTheDocument();
    expect(screen.getByText("Risk caveat")).toBeInTheDocument();
  });

  it("displays Unknown, Partial, Unavailable, and N/A honestly without converting null to zero", async () => {
    const resp = makeRiskResponse({
      risk_assessment: {
        disclaimer:
          "Risk score is a review-priority heuristic, not a probability that the code contains a bug.",
        score: null,
        level: "Unknown",
        data_completeness_pct: 0,
        factors: [
          {
            kind: "DependencyFanOut",
            nature: "MeasuredFact",
            status: "Unavailable",
            base_weight: 35,
            normalized_score: null,
            weighted_contribution: null,
            explanation: "Unavailable fan-out.",
            evidence: [{ type: "Unavailable", reason: "No crate roots" }],
          },
          {
            kind: "CodeChurn",
            nature: "MeasuredFact",
            status: "Partial",
            base_weight: 25,
            normalized_score: null,
            weighted_contribution: null,
            explanation: "Truncated history.",
            evidence: [],
          },
        ],
        summary_facts: {
          matched_changed_function_count: 0,
          changed_file_count: 1,
          unique_impacted_function_count: 0,
          max_impact_depth: 0,
          unresolved_call_count: 3,
          skipped_change_count: 6,
        },
        caveats: [],
      },
    });
    renderRisk(resp);

    expect(await screen.findAllByText("Unknown")).not.toHaveLength(0);
    expect(screen.queryByText("0/100")).not.toBeInTheDocument();
    expect(screen.getByText("Unavailable")).toBeInTheDocument();
    expect(screen.getByText("Partial")).toBeInTheDocument();
    expect(screen.getAllByText("N/A").length).toBeGreaterThan(0);
    expect(screen.getByText("Unavailable: No crate roots")).toBeInTheDocument();
  });

  it("renders honest empty and skipped states", () => {
    const { unmount } = renderRisk(null);
    expect(screen.getByText(/never displays mock risk scores/i)).toBeInTheDocument();
    unmount();

    renderRisk(makeRiskResponse({ risk_assessment: null }));
    expect(screen.getByText("Risk Assessment Was Skipped")).toBeInTheDocument();
  });

  it("uses light-theme green, amber, orange, red, and neutral tones across risk levels", () => {
    expect(riskLevelTone("High")).toContain("orange");
    expect(riskLevelTone("Critical")).toContain("red");
    expect(riskLevelTone("Moderate")).toContain("amber");
    expect(riskLevelTone("Low")).toContain("emerald");
    expect(riskLevelTone("Unknown")).toContain("zinc");
  });
});
