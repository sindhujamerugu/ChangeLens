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
      return "border-emerald-200 bg-emerald-50 text-emerald-700";
    case "Moderate":
      return "border-amber-200 bg-amber-50 text-amber-800";
    case "High":
      return "border-orange-200 bg-orange-50 text-orange-700";
    case "Critical":
      return "border-red-200 bg-red-50 text-red-700";
    case "Unknown":
    case null:
    default:
      return "border-zinc-200 bg-zinc-100 text-zinc-600";
  }
}

export function riskCategoryTone(
  category: RiskAssessmentDto["risk_category"] | null | undefined,
): string {
  switch (category) {
    case "LOW":
      return "border-emerald-200 bg-emerald-50 text-emerald-700";
    case "MEDIUM":
      return "border-amber-200 bg-amber-50 text-amber-800";
    case "HIGH":
      return "border-orange-200 bg-orange-50 text-orange-700";
    case "CRITICAL":
      return "border-red-200 bg-red-50 text-red-700";
    case "UNKNOWN":
    case null:
    case undefined:
    default:
      return "border-zinc-200 bg-zinc-100 text-zinc-600";
  }
}

export function confidenceBandTone(
  band: "NONE" | "LOW" | "MEDIUM" | "HIGH" | null | undefined,
): string {
  switch (band) {
    case "HIGH":
      return "border-emerald-200 bg-emerald-50 text-emerald-700";
    case "MEDIUM":
      return "border-sky-200 bg-sky-50 text-sky-700";
    case "LOW":
      return "border-amber-200 bg-amber-50 text-amber-800";
    case "NONE":
    case null:
    case undefined:
    default:
      return "border-zinc-200 bg-zinc-100 text-zinc-600";
  }
}

export function driverDirectionTone(
  direction: "INCREASES" | "DECREASES" | "UNCERTAIN",
): string {
  switch (direction) {
    case "INCREASES":
      return "border-red-200 bg-red-50 text-red-700";
    case "DECREASES":
      return "border-emerald-200 bg-emerald-50 text-emerald-700";
    case "UNCERTAIN":
    default:
      return "border-amber-200 bg-amber-50 text-amber-800";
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

/**
 * Format deduplicated, sorted unsupported file extensions for summary cards
 * (e.g. ".md" or ".css, .py", or "(no extension)" when blank).
 */
export function formatUnsupportedExtensions(
  coverage?: { unsupported_files: { extension: string }[] } | null,
): string {
  if (!coverage || coverage.unsupported_files.length === 0) return "";
  const exts = Array.from(
    new Set(
      coverage.unsupported_files.map((u) =>
        u.extension ? `.${u.extension}` : "(no extension)",
      ),
    ),
  ).sort();
  return exts.join(", ");
}
