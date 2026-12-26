import type { AnalyzeApiRequest, AnalyzeApiResponse } from "@/types/api";
import type {
  AnalysisHistoryEntry,
  GitHubHistoryMeta,
  HistorySummary,
  RecentRepoEntry,
} from "@/types/workspace";

const RECENT_REPOS_KEY = "changelens.recent_repos.v1";
const HISTORY_KEY = "changelens.analysis_history.v1";

export const MAX_RECENT_REPOS = 10;
export const MAX_HISTORY_ENTRIES = 20;
/** Skip persisting full response bodies larger than 256 KiB per entry. */
export const MAX_CACHED_RESPONSE_BYTES = 256 * 1024;

function normalizeRepoKey(path: string): string {
  return path.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
}

function safeReadJson<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) {
      return fallback;
    }
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function safeWriteRaw(key: string, value: string): boolean {
  try {
    window.localStorage.setItem(key, value);
    return true;
  } catch {
    return false;
  }
}

export function loadRecentRepos(): RecentRepoEntry[] {
  const raw = safeReadJson<unknown>(RECENT_REPOS_KEY, []);
  if (!Array.isArray(raw)) {
    return [];
  }
  return raw
    .filter(
      (entry): entry is RecentRepoEntry =>
        Boolean(entry) &&
        typeof entry === "object" &&
        typeof (entry as RecentRepoEntry).path === "string" &&
        (entry as RecentRepoEntry).path.trim().length > 0 &&
        typeof (entry as RecentRepoEntry).lastUsedAt === "string",
    )
    .slice(0, MAX_RECENT_REPOS);
}

export function saveRecentRepo(repoPath: string): RecentRepoEntry[] {
  const trimmed = repoPath.trim();
  if (!trimmed) {
    return loadRecentRepos();
  }
  const targetKey = normalizeRepoKey(trimmed);
  const next: RecentRepoEntry[] = [
    { path: trimmed, lastUsedAt: new Date().toISOString() },
    ...loadRecentRepos().filter((r) => normalizeRepoKey(r.path) !== targetKey),
  ].slice(0, MAX_RECENT_REPOS);

  safeWriteRaw(RECENT_REPOS_KEY, JSON.stringify(next));
  return next;
}

export function removeRecentRepo(repoPath: string): RecentRepoEntry[] {
  const targetKey = normalizeRepoKey(repoPath);
  const next = loadRecentRepos().filter(
    (r) => normalizeRepoKey(r.path) !== targetKey,
  );
  safeWriteRaw(RECENT_REPOS_KEY, JSON.stringify(next));
  return next;
}

export function buildHistorySummary(
  response: AnalyzeApiResponse,
): HistorySummary {
  const hasGraph = response.graph_stats !== null;
  const risk = response.risk_assessment;

  return {
    anyChangedFiles: response.metadata.any_changed_files,
    changedFileCount:
      response.analysis_coverage?.total_changed_files ??
      response.changed_files.length,
    changedFunctionCount: response.metadata.total_changed_functions,
    directImpactCount: hasGraph ? response.directly_impacted.length : null,
    indirectImpactCount: hasGraph ? response.indirectly_impacted.length : null,
    unresolvedCallCount: hasGraph
      ? response.graph_stats!.unresolved_call_count
      : null,
    skippedChangeCount: hasGraph
      ? response.graph_stats!.skipped_change_count
      : null,
    crateRootCount: hasGraph ? response.graph_stats!.crate_root_count : null,
    riskScore: risk ? risk.score : null,
    riskLevel: risk ? risk.level : null,
    dataCompletenessPct: risk ? risk.data_completeness_pct : null,
  };
}

function isValidHistoryEntry(value: unknown): value is AnalysisHistoryEntry {
  if (!value || typeof value !== "object") {
    return false;
  }
  const e = value as Partial<AnalysisHistoryEntry>;
  return (
    typeof e.id === "string" &&
    typeof e.createdAt === "string" &&
    Boolean(e.request) &&
    typeof e.request?.repo_path === "string" &&
    typeof e.request?.base_ref === "string" &&
    typeof e.request?.target_ref === "string" &&
    Boolean(e.summary) &&
    typeof e.responseOmittedForSize === "boolean"
  );
}

export function loadHistory(): AnalysisHistoryEntry[] {
  const raw = safeReadJson<unknown>(HISTORY_KEY, []);
  if (!Array.isArray(raw)) {
    return [];
  }
  return raw.filter(isValidHistoryEntry).slice(0, MAX_HISTORY_ENTRIES);
}

function persistHistorySafely(entries: AnalysisHistoryEntry[]): AnalysisHistoryEntry[] {
  const working = entries.slice(0, MAX_HISTORY_ENTRIES).map((e) => ({ ...e }));

  if (safeWriteRaw(HISTORY_KEY, JSON.stringify(working))) {
    return working;
  }

  // Quota exceeded: evict cached full responses oldest-first while keeping summaries.
  for (let i = working.length - 1; i >= 0; i -= 1) {
    if (working[i].response !== null) {
      working[i] = {
        ...working[i],
        response: null,
        responseOmittedForSize: true,
      };
      if (safeWriteRaw(HISTORY_KEY, JSON.stringify(working))) {
        return working;
      }
    }
  }

  // Last resort: trim oldest history entries until persistence succeeds.
  while (working.length > 0) {
    working.pop();
    if (safeWriteRaw(HISTORY_KEY, JSON.stringify(working))) {
      return working;
    }
  }

  return entries.slice(0, MAX_HISTORY_ENTRIES);
}

export function addHistoryEntry(
  request: Required<AnalyzeApiRequest>,
  response: AnalyzeApiResponse,
  github?: GitHubHistoryMeta,
): { entry: AnalysisHistoryEntry; history: AnalysisHistoryEntry[] } {
  const serializedSize = new TextEncoder().encode(
    JSON.stringify(response),
  ).byteLength;
  const tooLarge = serializedSize > MAX_CACHED_RESPONSE_BYTES;

  const id =
    typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(16).slice(2)}`;

  const entry: AnalysisHistoryEntry = {
    id,
    createdAt: new Date().toISOString(),
    request: { ...request },
    ...(github ? { github: { ...github } } : {}),
    summary: buildHistorySummary(response),
    response: tooLarge ? null : response,
    responseOmittedForSize: tooLarge,
  };

  const next = [entry, ...loadHistory()].slice(0, MAX_HISTORY_ENTRIES);
  const saved = persistHistorySafely(next);
  return { entry: saved[0] ?? entry, history: saved };
}

export function deleteHistoryEntry(id: string): AnalysisHistoryEntry[] {
  const next = loadHistory().filter((e) => e.id !== id);
  safeWriteRaw(HISTORY_KEY, JSON.stringify(next));
  return next;
}

export function clearHistoryStorage(): AnalysisHistoryEntry[] {
  try {
    window.localStorage.removeItem(HISTORY_KEY);
  } catch {
    // Ignore storage removal errors.
  }
  return [];
}
