import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  analyzeRepository,
  discoverRepository,
} from "@/lib/api-client";
import { WorkspaceProvider } from "@/context/WorkspaceContext";
import { WorkspacePage } from "@/pages/WorkspacePage";
import type {
  GitHubRepoDiscoveryResponse,
  GitHubStatusResponse,
} from "@/types/api";

function makeStatus(
  overrides: Partial<GitHubStatusResponse> = {},
): GitHubStatusResponse {
  return {
    oauth_configured: false,
    oauth_config_error: null,
    connected: false,
    user: null,
    ...overrides,
  };
}

function makeGhDiscovery(
  overrides: Partial<GitHubRepoDiscoveryResponse> = {},
): GitHubRepoDiscoveryResponse {
  return {
    repository: {
      owner: "sindhujamerugu",
      name: "ChangeLens",
      full_name: "sindhujamerugu/ChangeLens",
      html_url: "https://github.com/sindhujamerugu/ChangeLens",
      default_branch: "main",
      private: false,
      description: "Explainable change-impact analyzer",
      language: "Rust",
      pushed_at: "2026-12-25T10:00:00Z",
    },
    selected_branch: "main",
    branches: [{ name: "main", head_sha: "b".repeat(40), is_default: true }],
    is_empty: false,
    latest_commit: {
      hash: "b".repeat(40),
      short_hash: "bbbbbbb",
      summary: "Latest commit",
      author: "Alice",
      timestamp: "2026-12-25T10:00:00Z",
      parent_hashes: ["a".repeat(40)],
      is_merge: false,
      is_initial: false,
    },
    immediate_parents: [
      {
        hash: "a".repeat(40),
        short_hash: "aaaaaaa",
        summary: "Parent commit",
        author: "Alice",
        timestamp: "2026-12-24T10:00:00Z",
        parent_hashes: [],
        is_merge: false,
        is_initial: true,
      },
    ],
    is_merge_commit: false,
    requires_parent_selection: false,
    auto_comparison: {
      base_commit: {
        hash: "a".repeat(40),
        short_hash: "aaaaaaa",
        summary: "Parent commit",
        author: "Alice",
        timestamp: "2026-12-24T10:00:00Z",
        parent_hashes: [],
        is_merge: false,
        is_initial: true,
      },
      target_commit: {
        hash: "b".repeat(40),
        short_hash: "bbbbbbb",
        summary: "Latest commit",
        author: "Alice",
        timestamp: "2026-12-25T10:00:00Z",
        parent_hashes: ["a".repeat(40)],
        is_merge: false,
        is_initial: false,
      },
      label: "Previous Commit → Latest Commit",
    },
    warnings: [],
    ...overrides,
  };
}

function renderWorkspace() {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={["/workspace"]}>
        <WorkspaceProvider>
          <Routes>
            <Route path="/workspace" element={<WorkspacePage />} />
            <Route path="/results" element={<div>RESULTS_PAGE</div>} />
          </Routes>
        </WorkspaceProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("GitHub Repository-First Workspace UI", () => {
  beforeEach(() => {
    window.localStorage.clear();
    vi.restoreAllMocks();
  });

  it("shows honest unconfigured OAuth status and discovers a public GitHub repo automatically", async () => {
    vi.spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        new Response(JSON.stringify(makeStatus()), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify(makeGhDiscovery()), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      );

    renderWorkspace();
    expect(
      await screen.findByText(/OAuth not configured/i),
    ).toBeInTheDocument();
    // Local folder-path & manual ref fields are gone from the primary UX
    expect(
      screen.queryByLabelText(/Local Git Repository Path/i),
    ).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/Base Ref/i)).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText(/Public GitHub Repository URL/i), {
      target: { value: "https://github.com/sindhujamerugu/ChangeLens" },
    });
    fireEvent.click(screen.getByRole("button", { name: /Load Repository/i }));

    expect(
      await screen.findByText("sindhujamerugu/ChangeLens"),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/Previous Commit → Latest Commit/i),
    ).toBeInTheDocument();
    expect(screen.getByText("aaaaaaa")).toBeInTheDocument();
    expect(screen.getByText("bbbbbbb")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /Analyze Changes/i }),
    ).toBeEnabled();
  });

  it("enforces merge commit policy (b): disables Analyze until user selects an explicit parent", async () => {
    const mergeDiscovery = makeGhDiscovery({
      is_merge_commit: true,
      requires_parent_selection: true,
      auto_comparison: null,
      immediate_parents: [
        {
          hash: "1".repeat(40),
          short_hash: "1111111",
          summary: "Mainline tip",
          author: "Alice",
          timestamp: "2026-12-24T10:00:00Z",
          parent_hashes: [],
          is_merge: false,
          is_initial: false,
        },
        {
          hash: "2".repeat(40),
          short_hash: "2222222",
          summary: "Feature tip",
          author: "Bob",
          timestamp: "2026-12-24T12:00:00Z",
          parent_hashes: [],
          is_merge: false,
          is_initial: false,
        },
      ],
      warnings: ["Latest commit is a merge commit with multiple parents."],
    });

    vi.spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        new Response(JSON.stringify(makeStatus()), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify(mergeDiscovery), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      );

    renderWorkspace();
    fireEvent.click(
      await screen.findByRole("button", { name: /Load sindhujamerugu\/ChangeLens/i }),
    );

    const analyzeBtn = await screen.findByRole("button", {
      name: /Analyze Changes/i,
    });
    expect(analyzeBtn).toBeDisabled();

    fireEvent.click(screen.getByText("Feature tip"));
    expect(analyzeBtn).toBeEnabled();
  });

  it("shows Connect GitHub when OAuth is configured and handles empty repo / errors honestly", async () => {
    vi.spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        new Response(JSON.stringify(makeStatus({ oauth_configured: true })), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        }),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            error: {
              code: "GITHUB_RATE_LIMITED",
              message: "GitHub API rate limit exceeded.",
            },
          }),
          { status: 429, headers: { "Content-Type": "application/json" } },
        ),
      );

    renderWorkspace();
    expect(
      await screen.findByRole("link", { name: /Connect GitHub/i }),
    ).toHaveAttribute("href", "/api/github/auth/start");

    fireEvent.change(screen.getByLabelText(/Public GitHub Repository URL/i), {
      target: { value: "https://github.com/owner/repo" },
    });
    fireEvent.click(screen.getByRole("button", { name: /Load Repository/i }));

    expect(
      await screen.findByText("GITHUB_RATE_LIMITED"),
    ).toBeInTheDocument();
  });

  it("routes AI-Incident-Response-Agent URL strictly to GitHub endpoints and rejects GitHub URLs in legacy local helpers", async () => {
    const targetUrl =
      "https://github.com/sindhujamerugu/AI-Incident-Response-Agent";
    const ghDiscovery = makeGhDiscovery({
      repository: {
        owner: "sindhujamerugu",
        name: "AI-Incident-Response-Agent",
        full_name: "sindhujamerugu/AI-Incident-Response-Agent",
        html_url: targetUrl,
        default_branch: "main",
        private: false,
        description: null,
        language: "JavaScript",
        pushed_at: "2026-12-25T10:00:00Z",
      },
    });

    const calledUrls: string[] = [];
    const calledBodies: string[] = [];
    vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      const url = typeof input === "string" ? input : input.toString();
      calledUrls.push(url);
      if (init?.body) calledBodies.push(String(init.body));
      if (url === "/api/github/status") {
        return new Response(JSON.stringify(makeStatus()), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      }
      if (url === "/api/github/repo/discover") {
        return new Response(JSON.stringify(ghDiscovery), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      }
      if (url === "/api/github/analyze") {
        return new Response(
          JSON.stringify({
            metadata: {
              version: "0.1.0",
              repo_path: targetUrl,
              base_ref: "a".repeat(40),
              target_ref: "b".repeat(40),
              snapshot_ref: "b".repeat(40),
              any_changed_files: false,
              total_changed_functions: 0,
              files_with_function_hits: 0,
            },
            changed_files: [],
            changed_functions: [],
            graph_stats: null,
            matched_changed_functions: [],
            directly_impacted: [],
            indirectly_impacted: [],
            unresolved_calls: [],
            skipped_changes: [],
            module_diagnostics: [],
            risk_assessment: null,
            caveats: [],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      throw new Error(`Unexpected fetch to ${url}`);
    });

    renderWorkspace();
    fireEvent.change(screen.getByLabelText(/Public GitHub Repository URL/i), {
      target: { value: targetUrl },
    });
    fireEvent.click(screen.getByRole("button", { name: /Load Repository/i }));
    await screen.findByText("sindhujamerugu/AI-Incident-Response-Agent");
    fireEvent.click(screen.getByRole("button", { name: /Analyze Changes/i }));
    await screen.findByText("RESULTS_PAGE");

    expect(calledUrls).toContain("/api/github/repo/discover");
    expect(calledUrls).toContain("/api/github/analyze");
    expect(calledUrls).not.toContain("/api/repo/discover");
    expect(calledUrls).not.toContain("/api/analyze");
    expect(calledBodies).toContain(JSON.stringify({ repo_url: targetUrl }));

    // Legacy local helpers must refuse GitHub URLs explicitly.
    await expect(
      discoverRepository({ repo_path: targetUrl }),
    ).rejects.toMatchObject({ code: "INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT" });
    await expect(
      analyzeRepository({
        repo_path: targetUrl,
        base_ref: "HEAD~1",
        target_ref: "HEAD",
      }),
    ).rejects.toMatchObject({ code: "INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT" });
  });
});
