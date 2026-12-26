import { render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AutomationPage } from "@/pages/AutomationPage";

describe("Phase 5 — AutomationPage UI", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("renders webhook status, monitored repo risk/confidence, and background jobs", async () => {
    vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const url = typeof input === "string" ? input : input.toString();
      if (url.includes("/api/automation/status")) {
        return new Response(
          JSON.stringify({
            webhook_configured: true,
            monitored_repo_count: 1,
            enabled_repo_count: 1,
            pending_jobs: 0,
            running_jobs: 1,
            completed_jobs: 2,
            failed_jobs: 0,
            cancelled_jobs: 0,
            tracked_deliveries: 3,
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      if (url.includes("/api/automation/repos")) {
        return new Response(
          JSON.stringify({
            repositories: [
              {
                owner: "octo",
                repo: "demo",
                full_name: "octo/demo",
                repo_key: "octo/demo",
                html_url: "https://github.com/octo/demo",
                enabled: true,
                monitored_branches: ["main"],
                connected_by: null,
                connected_at_secs: 1730000000,
                last_event_at_secs: 1730000100,
                last_delivery_id: "del-1",
                last_analyzed_sha: "abcdef1234567890",
                last_job_status: "completed",
                last_job_id: "job-1",
                last_risk_score: 63,
                last_risk_category: "HIGH",
                last_confidence_pct: 55,
                last_confidence_band: "LOW",
                last_error: null,
              },
            ],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      if (url.includes("/api/automation/jobs")) {
        return new Response(
          JSON.stringify({
            jobs: [
              {
                id: "job-1",
                repo_key: "octo/demo",
                owner: "octo",
                repo: "demo",
                branch: "main",
                event_type: "pull_request.opened",
                pr_number: 12,
                base_sha: "1111111111111111111111111111111111111111",
                target_sha: "2222222222222222222222222222222222222222",
                delivery_id: "del-1",
                status: "completed",
                attempts: 1,
                max_attempts: 3,
                created_at_secs: 1730000100,
                started_at_secs: 1730000101,
                finished_at_secs: 1730000105,
                error: null,
                result_summary: {
                  risk_v1_score: 60,
                  risk_v1_level: "High",
                  risk_v2_score: 63,
                  risk_v2_category: "HIGH",
                  guardrail_applied: null,
                  confidence_pct: 55,
                  confidence_band: "LOW",
                  changed_files: 4,
                  changed_functions: 7,
                  direct_impacted: 3,
                  indirect_impacted: 1,
                  resolved_call_sites: 20,
                  internal_unresolved_call_sites: 5,
                  unsupported_call_sites: 0,
                  external_call_sites: 8,
                  unsupported_files: 0,
                  syntax_error_files: 0,
                  summary_explanation: "HIGH Risk summary",
                },
              },
            ],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      return new Response("{}", { status: 404 });
    });

    render(
      <MemoryRouter>
        <AutomationPage />
      </MemoryRouter>,
    );

    await waitFor(() => {
      expect(screen.getByText("Webhook Secret Active")).toBeInTheDocument();
    });
    expect(screen.getAllByText("octo/demo").length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText(/63\/100 HIGH/i).length).toBeGreaterThanOrEqual(
      1,
    );
    expect(screen.getAllByText(/55% LOW/i).length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText(/pull_request\.opened #12/i)).toBeInTheDocument();
  });
});
