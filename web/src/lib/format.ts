import type { AnalyzeApiRequest, RiskAssessmentDto } from "@/types/api";

export interface ValidationErrors {
  repo_path?: string;
  base_ref?: string;
  target_ref?: string;
}

function hasControlChars(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) {
      return true;
    }
  }
  return false;
}

export function validateAnalyzeForm(req: AnalyzeApiRequest): ValidationErrors {
  const errors: ValidationErrors = {};
  const repoPath = req.repo_path.trim();
  const baseRef = req.base_ref.trim();
  const targetRef = req.target_ref.trim();

  if (!repoPath) {
    errors.repo_path = "Repository path is required.";
  } else if (hasControlChars(repoPath)) {
    errors.repo_path = "Repository path must not contain control characters.";
  }

  if (!baseRef) {
    errors.base_ref = "Base ref is required (e.g. HEAD~1 or a commit SHA).";
  } else if (hasControlChars(baseRef)) {
    errors.base_ref = "Base ref must not contain control characters.";
  }

  if (!targetRef) {
    errors.target_ref = "Target ref is required (e.g. HEAD or a commit SHA).";
  } else if (hasControlChars(targetRef)) {
    errors.target_ref = "Target ref must not contain control characters.";
  }

  return errors;
}

export function formatRiskScore(score: number | null): string {
  return score === null ? "Unknown" : `${score}/100`;
}

export function formatNullableCount(value: number | null): string {
  return value === null ? "N/A" : String(value);
}

export function formatCompleteness(pct: number | null): string {
  return pct === null ? "N/A" : `${pct}%`;
}

export function riskLevelTone(level: RiskAssessmentDto["level"] | null): string {
  switch (level) {
    case "Low":
      return "border-emerald-accent/30 bg-emerald-accent/10 text-emerald-300";
    case "Moderate":
      return "border-amber-accent/30 bg-amber-accent/10 text-amber-200";
    case "High":
      return "border-rose-accent/35 bg-rose-accent/10 text-rose-200";
    case "Critical":
      return "border-rose-accent/55 bg-rose-accent/15 text-rose-100";
    case "Unknown":
    case null:
    default:
      return "border-slate-accent/35 bg-slate-accent/15 text-ink-muted";
  }
}

export function formatTimestamp(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return date.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function errorHintForCode(code: string): string | null {
  switch (code) {
    case "INVALID_REPO_PATH":
      return "Verify the full local directory path exists on the machine running changelens-server and contains a Git repository.";
    case "INVALID_GIT_REF":
    case "MISSING_GIT_OBJECT":
      return "Check that both refs exist in this repository (e.g. HEAD~1, HEAD, a branch name, tag, or commit SHA).";
    case "INVALID_REQUEST":
      return "Ensure repository path, base ref, and target ref are non-empty and contain no control characters.";
    case "PAYLOAD_TOO_LARGE":
      return "Request body exceeded the backend 64 KiB limit.";
    case "UNSUPPORTED_MEDIA_TYPE":
      return "Requests must use Content-Type: application/json.";
    case "INVALID_JSON":
      return "Verify the JSON request payload includes repo_path, base_ref, and target_ref.";
    case "SERVER_SHUTTING_DOWN":
    case "NETWORK_ERROR":
      return "Start or restart the backend with: cargo run --bin changelens-server";
    case "ANALYSIS_ERROR":
    case "INTERNAL_ERROR":
      return "The backend encountered an internal error while analyzing this comparison. Check server output if the issue persists.";
    case "REQUEST_CANCELLED":
      return "You can adjust inputs or run the analysis again whenever ready.";
    default:
      return null;
  }
}

export function dedupeCaveats(
  topLevel: string[],
  riskCaveats?: string[] | null,
): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const item of [...topLevel, ...(riskCaveats ?? [])]) {
    if (!seen.has(item)) {
      seen.add(item);
      result.push(item);
    }
  }
  return result;
}
