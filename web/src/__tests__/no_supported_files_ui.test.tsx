import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it } from "vitest";
import { WorkspaceProvider } from "@/context/WorkspaceContext";
import {
  buildImpactGraph,
  generateExplorerInsights,
} from "@/lib/graph-builder";
import { addHistoryEntry } from "@/lib/storage";
import { DashboardPage } from "@/pages/DashboardPage";
import { HistoryPage } from "@/pages/HistoryPage";
import { ResultsPage } from "@/pages/ResultsPage";
import type { AnalyzeApiResponse } from "@/types/api";

const scholarsyncResponse: AnalyzeApiResponse = {
  metadata: {
    version: "0.1.0",
    repo_path: "https://github.com/sindhujamerugu/Scholarsync",
    base_ref: "150b872d4b222aef854ab7831739145313615767",
    target_ref: "7a9132d4e625c14d4904222377d032dbd785facd",
    snapshot_ref: "7a9132d4e625c14d4904222377d032dbd785facd",
    any_changed_files: true,
    total_changed_functions: 0,
    files_with_function_hits: 0,
  },
  analysis_coverage: {
    analysis_status: "NoSupportedFiles",
    supported_languages: ["rust", "javascript", "typescript"],
    total_changed_files: 1,
    analyzed_file_count: 0,
    unsupported_file_count: 1,
    language_counts: [
      {
        language: "markdown",
        changed_count: 1,
        analyzed_count: 0,
        unsupported_count: 1,
      },
    ],
    unsupported_files: [
      {
        old_path: "",
        new_path: "SCHOLARSHIP_REMOVAL_SUMMARY.md",
        status: "Added",
        extension: "md",
        detected_language: "markdown",
        reason:
          "File type '.md' (markdown) is not currently supported by ChangeLens static analyzers.",
      },
    ],
    diagnostics: [],
  },
  changed_files: [],
  changed_functions: [],
  graph_stats: {
    crate_root_count: 0,
    node_count: 0,
    edge_count: 0,
    unresolved_call_count: 0,
    skipped_change_count: 0,
    resolution_metrics: {
      total_call_sites: 0,
      resolved_call_sites: 0,
      ambiguous_call_sites: 0,
      unsupported_call_sites: 0,
      unresolved_call_sites: 0,
      external_call_sites: 0,
      internal_unresolved_call_sites: 0,
      resolution_ratio_pct: null,
    },
  },
  matched_changed_functions: [],
  directly_impacted: [],
  indirectly_impacted: [],
  resolved_edges: [],
  unresolved_calls: [],
  skipped_changes: [],
  module_diagnostics: [],
  risk_assessment: {
    disclaimer: "Heuristic review-priority indicator.",
    score: null,
    level: "Unknown",
    data_completeness_pct: 0,
    factors: [],
    summary_facts: {
      matched_changed_function_count: 0,
      changed_file_count: 0,
      unique_impacted_function_count: 0,
      max_impact_depth: 0,
      unresolved_call_count: 0,
      skipped_change_count: 0,
    },
    caveats: [
      "No supported source files were analyzed: all 1 changed file(s) use unsupported languages/file types.",
    ],
    risk_category: "UNKNOWN",
    intelligence_score: null,
    confidence: {
      score_pct: 0,
      band: "NONE",
      language_coverage_pct: 0,
      factor_availability_pct: 0,
      resolution_ratio_pct: null,
      match_completeness_pct: null,
      reasons: ["0 of changed files matched a supported static analyzer."],
      disclaimer: "Evidence completeness only.",
    },
    dimensions: [],
    drivers: [],
    summary_explanation:
      "UNKNOWN Risk: all 1 changed file(s) are outside currently supported analyzers.",
    limitations: [],
    historical_validation: null,
  },
  caveats: [],
};

describe("NoSupportedFiles UI clarity (Dashboard & Results)", () => {
  beforeEach(() => {
    localStorage.clear();
    addHistoryEntry(
      {
        repo_path: scholarsyncResponse.metadata.repo_path,
        base_ref: scholarsyncResponse.metadata.base_ref,
        target_ref: scholarsyncResponse.metadata.target_ref,
        include_graph: true,
        include_risk: true,
      },
      scholarsyncResponse,
    );
  });

  it("Dashboard distinguishes 1 total changed file from 0 analyzed source files and keeps UNKNOWN / 0%", () => {
    render(
      <MemoryRouter initialEntries={["/"]}>
        <WorkspaceProvider>
          <Routes>
            <Route path="/" element={<DashboardPage />} />
          </Routes>
        </WorkspaceProvider>
      </MemoryRouter>,
    );

    expect(
      screen.getByText(/0 analyzed · 1 unsupported \(\.md\)/i),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/SCHOLARSHIP_REMOVAL_SUMMARY\.md/i),
    ).toBeInTheDocument();
    expect(screen.getAllByText(/UNKNOWN/i).length).toBeGreaterThanOrEqual(1);
    expect(
      screen.getByText(/No supported source code analyzed · completeness 0%/i),
    ).toBeInTheDocument();
  });

  it("History reports 1 changed file (not 0) and avoids duplicate Unknown Unknown label", () => {
    render(
      <MemoryRouter initialEntries={["/history"]}>
        <WorkspaceProvider>
          <Routes>
            <Route path="/history" element={<HistoryPage />} />
          </Routes>
        </WorkspaceProvider>
      </MemoryRouter>,
    );

    expect(screen.getByText("Unknown")).toBeInTheDocument();
    expect(screen.queryByText(/Unknown Unknown/i)).not.toBeInTheDocument();
    expect(screen.getByText(/file\(s\)/i).textContent).toContain("1");
  });

  it("Explorer insights explain NoSupportedFiles instead of blaming Cargo crate roots", () => {
    const built = buildImpactGraph(scholarsyncResponse, {
      showChanged: true,
      showDirect: true,
      showIndirect: true,
      showUnresolved: true,
      searchQuery: "",
    });
    const insights = generateExplorerInsights(scholarsyncResponse, built);

    expect(
      insights.some((i) => i.title === "No supported source files analyzed"),
    ).toBe(true);
    expect(
      insights.some((i) => i.title === "No crate roots discovered"),
    ).toBe(false);
  });

  it("Results distinguishes total changed files, extensions, unsupported filename, UNKNOWN risk, and 0% completeness", () => {
    render(
      <MemoryRouter initialEntries={["/history"]}>
        <WorkspaceProvider>
          <Routes>
            <Route path="/history" element={<HistoryPage />} />
            <Route path="/results" element={<ResultsPage />} />
          </Routes>
        </WorkspaceProvider>
      </MemoryRouter>,
    );

    fireEvent.click(screen.getByRole("button", { name: /Open Results/i }));

    expect(
      screen.getByText(/0 analyzed · 1 unsupported \(\.md\)/i),
    ).toBeInTheDocument();
    expect(
      screen.getAllByText(/SCHOLARSHIP_REMOVAL_SUMMARY\.md/i).length,
    ).toBeGreaterThanOrEqual(1);
    expect(
      screen.getAllByText(/No supported source code was available for analysis/i)
        .length,
    ).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText(/Unknown/i).length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText(/N\/A/i).length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText(/0%/i).length).toBeGreaterThanOrEqual(1);
  });
});
