import type {
  AnalyzeApiRequest,
  AnalyzeApiResponse,
  ErrorResponse,
  GitHubAnalyzeRequest,
  GitHubRepoDiscoveryResponse,
  GitHubRepoListResponse,
  GitHubStatusResponse,
  HealthResponse,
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

function isGitHubUrl(raw: string): boolean {
  const lower = raw.trim().toLowerCase();
  return (
    lower.startsWith("https://github.com/") ||
    lower.startsWith("http://github.com/")
  );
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
