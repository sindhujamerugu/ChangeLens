import type { AnalyzeApiRequest, AnalyzeApiResponse } from "@/types/api";

export interface RecentRepoEntry {
  path: string;
  lastUsedAt: string;
}

export interface HistorySummary {
  anyChangedFiles: boolean;
  changedFileCount: number;
  changedFunctionCount: number;
  directImpactCount: number | null;
  indirectImpactCount: number | null;
  unresolvedCallCount: number | null;
  skippedChangeCount: number | null;
  crateRootCount: number | null;
  riskScore: number | null;
  riskLevel: "Unknown" | "Low" | "Moderate" | "High" | "Critical" | null;
  dataCompletenessPct: number | null;
}

export interface GitHubHistoryMeta {
  owner: string;
  repo: string;
  branch: string;
  base_sha: string;
  target_sha: string;
}

export interface AnalysisHistoryEntry {
  id: string;
  createdAt: string;
  request: Required<AnalyzeApiRequest>;
  /** Present for runs initiated through the GitHub-first workflow so Re-run preserves branch/SHAs. */
  github?: GitHubHistoryMeta;
  summary: HistorySummary;
  /** Stored only when serialized JSON stays within storage safeguard limits. */
  response: AnalyzeApiResponse | null;
  responseOmittedForSize: boolean;
}
