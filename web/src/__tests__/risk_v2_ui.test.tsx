import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it } from "vitest";
import { WorkspaceProvider } from "@/context/WorkspaceContext";
import { DashboardPage } from "@/pages/DashboardPage";
import { RiskPage } from "@/pages/RiskPage";
import { addHistoryEntry } from "@/lib/storage";
import type { AnalyzeApiResponse } from "@/types/api";

const v2Response: AnalyzeApiResponse = {
  metadata: {
    version: "0.1.0",
    repo_path: "https://github.com/sindhujamerugu/FoodGuard-AI",
    base_ref: "97576c4dbecfac91d3b3bde3cefa2e59b4d78064",
    target_ref: "04fc45057c632d667a906f4b00ec78f46f334cee",
    snapshot_ref: "04fc45057c632d667a906f4b00ec78f46f334cee",
    any_changed_files: true,
    total_changed_functions: 47,
    files_with_function_hits: 14,
  },
  analysis_coverage: {
    analysis_status: "Partial",
    supported_languages: ["rust", "javascript", "typescript"],
    total_changed_files: 107,
    analyzed_file_count: 50,
    unsupported_file_count: 57,
    language_counts: [
      { language: "typescript", changed_count: 50, analyzed_count: 50, unsupported_count: 0 },
      { language: "python", changed_count: 43, analyzed_count: 0, unsupported_count: 43 },
    ],
    unsupported_files: [],
    diagnostics: [],
  },
  changed_files: [],
  changed_functions: [],
  graph_stats: {
    crate_root_count: 0,
    node_count: 206,
    edge_count: 895,
    unresolved_call_count: 2724,
    skipped_change_count: 10,
    resolution_metrics: {
      total_call_sites: 3619,
      resolved_call_sites: 895,
      ambiguous_call_sites: 0,
      unsupported_call_sites: 2,
      unresolved_call_sites: 2722,
      resolution_ratio_pct: 25,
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
    disclaimer: "Risk score is a review-priority heuristic, not a probability that the code contains a bug.",
    score: 23,
    level: "Low",
    data_completeness_pct: 100,
    factors: [],
    summary_facts: {
      matched_changed_function_count: 37,
      changed_file_count: 50,
      unique_impacted_function_count: 23,
      max_impact_depth: 2,
      unresolved_call_count: 2724,
      skipped_change_count: 10,
    },
    caveats: [],
    risk_category: "HIGH",
    intelligence_score: 57,
    confidence: {
      score_pct: 53,
      band: "MEDIUM",
      language_coverage_pct: 47,
      factor_availability_pct: 100,
      resolution_ratio_pct: 25,
      match_completeness_pct: 79,
      reasons: ["Language coverage: 47% (50/107 changed files analyzed)."],
      disclaimer: "Analysis confidence reflects completeness of static evidence, not a calibrated probability.",
    },
    dimensions: [
      {
        kind: "DependencyImpact",
        status: "Available",
        base_weight: 35,
        normalized_score: 70,
        weighted_contribution: 25,
        explanation: "23 impacted functions (21 direct, 2 indirect).",
      },
      {
        kind: "ChangeComplexity",
        status: "Available",
        base_weight: 20,
        normalized_score: 50,
        weighted_contribution: 10,
        explanation: "34 added, 13 modified, 0 deleted functions.",
      },
      {
        kind: "TestProtection",
        status: "Available",
        base_weight: 20,
        normalized_score: 15,
        weighted_contribution: 3,
        explanation: "Associated test files changed in this diff.",
      },
      {
        kind: "ResolutionQuality",
        status: "Available",
        base_weight: 25,
        normalized_score: 76,
        weighted_contribution: 19,
        explanation: "895 resolved edges, 2724 unresolved calls.",
      },
    ],
    drivers: [
      {
        dimension: "DependencyImpact",
        direction: "INCREASES",
        contribution_pts: 25,
        explanation: "23 impacted functions.",
      },
      {
        dimension: "TestProtection",
        direction: "DECREASES",
        contribution_pts: 3,
        explanation: "Tests changed in this diff.",
      },
    ],
    summary_explanation: "HIGH Risk: 47 changed functions affected 23 downstream callers.",
    limitations: ["57 of 107 changed files use unsupported languages."],
    historical_validation: {
      feasible: false,
      commits_inspected: 19,
      fix_keyword_commits: 0,
      revert_commits: 0,
      truncated: false,
      summary: "Historical validation is not yet feasible reliably from commit keywords alone.",
    },
  },
  caveats: [],
};

describe("Phase 2 Light Theme — Risk Intelligence v2 & Dashboard UI", () => {
  beforeEach(() => {
    window.localStorage.clear();
    addHistoryEntry(
      {
        repo_path: v2Response.metadata.repo_path,
        base_ref: v2Response.metadata.base_ref,
        target_ref: v2Response.metadata.target_ref,
        include_graph: true,
        include_risk: true,
      },
      v2Response,
    );
  });

  it("renders Dashboard with v2 risk score, separate confidence, and resolution ratio", () => {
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
      screen.getAllByText("sindhujamerugu/FoodGuard-AI").length,
    ).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("57/100")).toBeInTheDocument();
    expect(screen.getAllByText("HIGH").length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("53%").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("MEDIUM")).toBeInTheDocument();
    expect(screen.getByText(/25% resolved \(895\/3619\)/i)).toBeInTheDocument();
  });

  it("navigates from Dashboard to RiskPage and renders all v2 dimensions, drivers, and metrics", () => {
    render(
      <MemoryRouter initialEntries={["/"]}>
        <WorkspaceProvider>
          <Routes>
            <Route path="/" element={<DashboardPage />} />
            <Route path="/risk" element={<RiskPage />} />
          </Routes>
        </WorkspaceProvider>
      </MemoryRouter>,
    );

    fireEvent.click(screen.getByRole("button", { name: /Risk Report →/i }));
    expect(screen.getByText("Risk Intelligence Report")).toBeInTheDocument();
    expect(screen.getByText("57/100")).toBeInTheDocument();
    expect(screen.getAllByText("HIGH").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("Analysis Confidence (Separate from Risk)")).toBeInTheDocument();
    expect(screen.getAllByText("53%").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("INCREASES")).toBeInTheDocument();
    expect(screen.getByText("DECREASES")).toBeInTheDocument();
    expect(screen.getByText(/Resolved: 895/i)).toBeInTheDocument();
    expect(
      screen.getByText(/Historical Validation Feasibility \(Excluded from Risk Score\)/i),
    ).toBeInTheDocument();
  });
});
