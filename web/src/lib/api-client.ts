import type {
  AnalysisJobDto,
  AnalyzeApiRequest,
  AnalyzeApiResponse,
  AutomationStatusDto,
  ErrorResponse,
  GitHubAnalyzeRequest,
  GitHubRepoDiscoveryResponse,
  GitHubRepoListResponse,
  GitHubStatusResponse,
  HealthResponse,
  MonitoredRepoDto,
  RepoDiscoverRequest,
  RepoDiscoveryResponse,
} from "@/types/api";

export interface ApiErrorOptions {
  status: number;
  code: string;
  message: string;
  isNetworkError?: boolean;
  isAborted?: boolean;
}

export class ApiError extends Error {
  public readonly status: number;
  public readonly code: string;
  public readonly isNetworkError: boolean;
  public readonly isAborted: boolean;

  constructor({
    status,
    code,
    message,
    isNetworkError = false,
    isAborted = false,
  }: ApiErrorOptions) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.isNetworkError = isNetworkError;
    this.isAborted = isAborted;
  }
}

function isAbortError(err: unknown): boolean {
  return err instanceof DOMException && err.name === "AbortError";
}

function isErrorResponsePayload(value: unknown): value is ErrorResponse {
  if (!value || typeof value !== "object") {
    return false;
  }
  const maybeError = (value as { error?: unknown }).error;
  if (!maybeError || typeof maybeError !== "object") {
    return false;
  }
  const body = maybeError as { code?: unknown; message?: unknown };
  return typeof body.code === "string" && typeof body.message === "string";
}

async function parseErrorResponse(response: Response): Promise<ApiError> {
  const rawText = await response.text().catch(() => "");
  if (rawText) {
    try {
      const parsed: unknown = JSON.parse(rawText);
      if (isErrorResponsePayload(parsed)) {
        return new ApiError({
          status: response.status,
          code: parsed.error.code,
          message: parsed.error.message,
        });
      }
    } catch {
      // Fall through to generic HTTP error message below.
    }
  }

  return new ApiError({
    status: response.status,
    code: `HTTP_${response.status}`,
    message:
      rawText.trim() ||
      response.statusText ||
      `Request failed with HTTP status ${response.status}.`,
  });
}

async function requestJson<T>(
  path: string,
  init: RequestInit,
): Promise<T> {
  let response: Response;
  try {
    response = await fetch(path, { credentials: "include", ...init });
  } catch (err) {
    if (isAbortError(err)) {
      throw new ApiError({
        status: 0,
        code: "REQUEST_CANCELLED",
        message: "Analysis request was cancelled.",
        isAborted: true,
      });
    }
    throw new ApiError({
      status: 0,
      code: "NETWORK_ERROR",
      message:
        "Could not reach the ChangeLens API server. Confirm it is running and reachable via the dev proxy.",
      isNetworkError: true,
    });
  }

  if (!response.ok) {
    throw await parseErrorResponse(response);
  }

  try {
    return (await response.json()) as T;
  } catch {
    throw new ApiError({
      status: response.status,
      code: "INVALID_RESPONSE",
      message: "Backend returned an invalid JSON payload.",
    });
  }
}

export async function getHealth(signal?: AbortSignal): Promise<HealthResponse> {
  const data = await requestJson<Partial<HealthResponse>>("/health", {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });

  if (typeof data.status !== "string" || typeof data.version !== "string") {
    throw new ApiError({
      status: 200,
      code: "INVALID_RESPONSE",
      message: "Unexpected /health response payload.",
    });
  }

  return { status: data.status, version: data.version };
}

export async function getGitHubStatus(
  signal?: AbortSignal,
): Promise<GitHubStatusResponse> {
  return requestJson<GitHubStatusResponse>("/api/github/status", {
    method: "GET",
    headers: { Accept: "application/json" },
    signal,
  });
}

export async function logoutGitHub(): Promise<void> {
  await requestJson<{ connected: boolean }>("/api/github/logout", {
    method: "POST",
    headers: { Accept: "application/json" },
  });
}

export async function listGitHubRepos(
  params: { q?: string; page?: number; per_page?: number } = {},
  signal?: AbortSignal,
): Promise<GitHubRepoListResponse> {
  const qs = new URLSearchParams();
  if (params.q) qs.set("q", params.q);
  qs.set("page", String(params.page ?? 1));
  qs.set("per_page", String(params.per_page ?? 30));
  return requestJson<GitHubRepoListResponse>(
    `/api/github/repos?${qs.toString()}`,
    {
      method: "GET",
      headers: { Accept: "application/json" },
      signal,
    },
  );
}

export async function discoverGitHubRepo(
  payload: { repo_url?: string; owner?: string; repo?: string; branch?: string },
  signal?: AbortSignal,
): Promise<GitHubRepoDiscoveryResponse> {
  return requestJson<GitHubRepoDiscoveryResponse>("/api/github/repo/discover", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify(payload),
    signal,
  });
}

export async function analyzeGitHubRepo(
  request: GitHubAnalyzeRequest,
  signal?: AbortSignal,
): Promise<AnalyzeApiResponse> {
  return requestJson<AnalyzeApiResponse>("/api/github/analyze", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify({
      ...request,
      include_graph: request.include_graph ?? true,
      include_risk:
        request.include_graph === false ? false : (request.include_risk ?? true),
    }),
    signal,
  });
}

export function isGitHubUrl(raw: string): boolean {
  const lower = raw.trim().toLowerCase();
  return (
    lower.startsWith("https://github.com/") ||
    lower.startsWith("http://github.com/")
  );
}

/** Parse a GitHub repository URL into `{ owner, repo }` if strictly valid. */
export function parseGitHubRepoUrl(
  raw: string,
): { owner: string; repo: string; html_url: string } | null {
  const trimmed = raw.trim();
  if (!trimmed.toLowerCase().startsWith("https://github.com/")) {
    return null;
  }
  const rest = trimmed.slice("https://github.com/".length).replace(/\/+$/, "");
  if (rest.includes("?") || rest.includes("#") || rest.includes("@")) {
    return null;
  }
  const parts = rest.split("/");
  if (parts.length !== 2) return null;
  const owner = parts[0];
  const repo = parts[1].replace(/\.git$/i, "");
  if (!owner || !repo || owner === "." || owner === ".." || repo === "." || repo === "..") {
    return null;
  }
  return {
    owner,
    repo,
    html_url: `https://github.com/${owner}/${repo}`,
  };
}

export async function discoverRepository(
  request: RepoDiscoverRequest,
  signal?: AbortSignal,
): Promise<RepoDiscoveryResponse> {
  if (isGitHubUrl(request.repo_path)) {
    throw new ApiError({
      status: 400,
      code: "INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT",
      message:
        "GitHub URLs must use POST /api/github/repo/discover via discoverGitHubRepo().",
    });
  }
  return requestJson<RepoDiscoveryResponse>("/api/repo/discover", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify({
      repo_path: request.repo_path.trim(),
      max_commits: request.max_commits ?? 30,
    }),
    signal,
  });
}

export async function analyzeRepository(
  request: AnalyzeApiRequest,
  signal?: AbortSignal,
): Promise<AnalyzeApiResponse> {
  if (isGitHubUrl(request.repo_path)) {
    throw new ApiError({
      status: 400,
      code: "INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT",
      message:
        "GitHub URLs must use POST /api/github/analyze via analyzeGitHubRepo().",
    });
  }
  const payload: Required<AnalyzeApiRequest> = {
    repo_path: request.repo_path.trim(),
    base_ref: request.base_ref.trim(),
    target_ref: request.target_ref.trim(),
    include_graph: request.include_graph ?? true,
    include_risk:
      request.include_graph === false ? false : (request.include_risk ?? true),
  };

  return requestJson<AnalyzeApiResponse>("/api/analyze", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: JSON.stringify(payload),
    signal,
  });
}

// ---------------------------------------------------------------------------
// Phase 5 — GitHub Automation & Background Job API Client
// ---------------------------------------------------------------------------

export async function getAutomationStatus(
  signal?: AbortSignal,
): Promise<AutomationStatusDto> {
  return requestJson<AutomationStatusDto>("/api/automation/status", { signal });
}

export async function listMonitoredRepos(
  signal?: AbortSignal,
): Promise<{ repositories: MonitoredRepoDto[] }> {
  return requestJson<{ repositories: MonitoredRepoDto[] }>(
    "/api/automation/repos",
    { signal },
  );
}

export async function connectMonitoredRepo(payload: {
  repo_url?: string;
  owner?: string;
  repo?: string;
  enabled?: boolean;
  monitored_branches?: string[];
}): Promise<MonitoredRepoDto> {
  return requestJson<MonitoredRepoDto>("/api/automation/repos", {
    method: "POST",
    headers: { "Content-Type": "application/json", Accept: "application/json" },
    body: JSON.stringify(payload),
  });
}

export async function updateMonitoredRepo(
  owner: string,
  repo: string,
  payload: { enabled?: boolean; monitored_branches?: string[] },
): Promise<MonitoredRepoDto> {
  return requestJson<MonitoredRepoDto>(
    `/api/automation/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}`,
    {
      method: "PATCH",
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      body: JSON.stringify(payload),
    },
  );
}

export async function disconnectMonitoredRepo(
  owner: string,
  repo: string,
): Promise<{ disconnected: boolean }> {
  return requestJson<{ disconnected: boolean }>(
    `/api/automation/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}`,
    { method: "DELETE" },
  );
}

export async function triggerManualAutomationAnalyze(
  owner: string,
  repo: string,
): Promise<{ status: string; job: AnalysisJobDto }> {
  return requestJson<{ status: string; job: AnalysisJobDto }>(
    `/api/automation/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/analyze`,
    { method: "POST" },
  );
}

export async function listAutomationJobs(
  params?: { repo?: string; status?: string },
  signal?: AbortSignal,
): Promise<{ jobs: AnalysisJobDto[] }> {
  const qs = new URLSearchParams();
  if (params?.repo) qs.set("repo", params.repo);
  if (params?.status) qs.set("status", params.status);
  const suffix = qs.toString() ? `?${qs.toString()}` : "";
  return requestJson<{ jobs: AnalysisJobDto[] }>(
    `/api/automation/jobs${suffix}`,
    { signal },
  );
}

export async function cancelAutomationJob(id: string): Promise<AnalysisJobDto> {
  return requestJson<AnalysisJobDto>(
    `/api/automation/jobs/${encodeURIComponent(id)}/cancel`,
    { method: "POST" },
  );
}

export async function retryAutomationJob(id: string): Promise<AnalysisJobDto> {
  return requestJson<AnalysisJobDto>(
    `/api/automation/jobs/${encodeURIComponent(id)}/retry`,
    { method: "POST" },
  );
}
