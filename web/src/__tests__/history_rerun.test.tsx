import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { WorkspaceProvider } from "@/context/WorkspaceContext";
import { HistoryPage } from "@/pages/HistoryPage";
import { addHistoryEntry } from "@/lib/storage";
import type { AnalyzeApiResponse } from "@/types/api";

function makeResponse(repoPath: string, base: string, target: string): AnalyzeApiResponse {
  return {
    metadata: {
      version: "0.1.0",
      repo_path: repoPath,
      base_ref: base,
      target_ref: target,
      snapshot_ref: target,
      any_changed_files: true,
      total_changed_functions: 1,
      files_with_function_hits: 1,
    },
    analysis_coverage: {
      analysis_status: "Complete",
      supported_languages: ["rust", "javascript", "typescript"],
      total_changed_files: 1,
      analyzed_file_count: 1,
      unsupported_file_count: 0,
      language_counts: [
        { language: "javascript", changed_count: 1, analyzed_count: 1, unsupported_count: 0 },
      ],
      unsupported_files: [],
      diagnostics: [],
    },
    changed_files: [],
    changed_functions: [],
    graph_stats: {
      crate_root_count: 0,
      node_count: 2,
      edge_count: 1,
      unresolved_call_count: 0,
      skipped_change_count: 0,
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
      score: 12,
      level: "Low",
      data_completeness_pct: 100,
      factors: [],
      summary_facts: {
        matched_changed_function_count: 1,
        changed_file_count: 1,
        unique_impacted_function_count: 0,
        max_impact_depth: 0,
        unresolved_call_count: 0,
        skipped_change_count: 0,
      },
      caveats: [],
    },
    caveats: [],
  };
}

function renderHistory() {
  return render(
    <MemoryRouter initialEntries={["/history"]}>
      <WorkspaceProvider>
        <Routes>
          <Route path="/history" element={<HistoryPage />} />
          <Route path="/results" element={<div>RESULTS_VIEW</div>} />
        </Routes>
      </WorkspaceProvider>
    </MemoryRouter>,
  );
}

describe("HistoryPage GitHub re-run workflow", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("re-runs a public GitHub history entry via /api/github/analyze preserving branch and SHAs", async () => {
    const baseSha = "caae06b096edd77cba7cbc258bae7837a2a31a63";
    const targetSha = "0534a6702b5a8c08184e68af1478e1f44827635b";
    addHistoryEntry(
      {
        repo_path: "https://github.com/sindhujamerugu/AI-Incident-Response-Agent",
        base_ref: baseSha,
        target_ref: targetSha,
        include_graph: true,
        include_risk: true,
      },
      makeResponse("https://github.com/sindhujamerugu/AI-Incident-Response-Agent", baseSha, targetSha),
      {
        owner: "sindhujamerugu",
        repo: "AI-Incident-Response-Agent",
        branch: "main",
        base_sha: baseSha,
        target_sha: targetSha,
      },
    );

    const fetchMock = vi.spyOn(globalThis, "fetch").mockResolvedValue(
      new Response(
        JSON.stringify(
          makeResponse("https://github.com/sindhujamerugu/AI-Incident-Response-Agent", baseSha, targetSha),
        ),
        { status: 200, headers: { "Content-Type": "application/json" } },
      ),
    );

    renderHistory();
    fireEvent.click(screen.getByRole("button", { name: /Re-run/i }));

    await waitFor(() => {
      expect(screen.getByText("RESULTS_VIEW")).toBeInTheDocument();
    });

    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/github/analyze");
    expect(JSON.parse(String(init?.body))).toEqual({
      owner: "sindhujamerugu",
      repo: "AI-Incident-Response-Agent",
      branch: "main",
      base_sha: baseSha,
      target_sha: targetSha,
      include_graph: true,
      include_risk: true,
    });
  });

  it("sends credentials for authorized private GitHub history re-run and prevents duplicate clicks", async () => {
    const baseSha = "1111111111111111111111111111111111111111";
    const targetSha = "2222222222222222222222222222222222222222";
    addHistoryEntry(
      {
        repo_path: "https://github.com/acme/private-app",
        base_ref: baseSha,
        target_ref: targetSha,
        include_graph: true,
        include_risk: false,
      },
      makeResponse("https://github.com/acme/private-app", baseSha, targetSha),
      {
        owner: "acme",
        repo: "private-app",
        branch: "release",
        base_sha: baseSha,
        target_sha: targetSha,
      },
    );

    let resolveFetch!: (res: Response) => void;
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(
      () =>
        new Promise<Response>((resolve) => {
          resolveFetch = resolve;
        }),
    );

    renderHistory();
    const rerunBtn = screen.getByRole("button", { name: /Re-run/i });
    fireEvent.click(rerunBtn);
    fireEvent.click(rerunBtn);

    // Duplicate click must be ignored and button disabled while loading.
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0][1]?.credentials).toBe("include");
    await waitFor(() => {
      expect(rerunBtn).toBeDisabled();
    });

    resolveFetch(
      new Response(
        JSON.stringify(makeResponse("https://github.com/acme/private-app", baseSha, targetSha)),
        { status: 200, headers: { "Content-Type": "application/json" } },
      ),
    );
    await waitFor(() => {
      expect(screen.getByText("RESULTS_VIEW")).toBeInTheDocument();
    });
  });

  it("shows honest error state when GitHub re-run fails without falling back to /api/analyze", async () => {
    const baseSha = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const targetSha = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    addHistoryEntry(
      {
        repo_path: "https://github.com/acme/missing-repo",
        base_ref: baseSha,
        target_ref: targetSha,
        include_graph: true,
        include_risk: true,
      },
      makeResponse("https://github.com/acme/missing-repo", baseSha, targetSha),
      {
        owner: "acme",
        repo: "missing-repo",
        branch: "main",
        base_sha: baseSha,
        target_sha: targetSha,
      },
    );

    const fetchMock = vi.spyOn(globalThis, "fetch").mockResolvedValue(
      new Response(
        JSON.stringify({
          error: {
            code: "GITHUB_NOT_FOUND",
            message: "Repository not found or requires authentication.",
          },
        }),
        { status: 404, headers: { "Content-Type": "application/json" } },
      ),
    );

    renderHistory();
    fireEvent.click(screen.getByRole("button", { name: /Re-run/i }));

    await waitFor(() => {
      expect(
        screen.getByText(/Repository not found or requires authentication/i),
      ).toBeInTheDocument();
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(fetchMock.mock.calls[0][0]).toBe("/api/github/analyze");
  });
});
