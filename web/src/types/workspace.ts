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

export interface AnalysisHistoryEntry {
  id: string;
  createdAt: string;
  request: Required<AnalyzeApiRequest>;
  summary: HistorySummary;
  /** Stored only when serialized JSON stays within storage safeguard limits. */
  response: AnalyzeApiResponse | null;
  responseOmittedForSize: boolean;
}
