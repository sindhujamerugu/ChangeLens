import { useCallback, useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useWorkspace } from "@/context/WorkspaceContext";
import {
  ApiError,
  analyzeGitHubRepo,
  analyzeRepository,
  discoverGitHubRepo,
  isGitHubUrl,
  parseGitHubRepoUrl,
} from "@/lib/api-client";
import type { AnalyzeApiRequest, AnalyzeApiResponse } from "@/types/api";
import type { GitHubHistoryMeta } from "@/types/workspace";

interface UseAnalyzeOptions {
  /** Navigate to /results automatically only after a successful response. */
  navigateOnSuccess?: boolean;
}

const COMMIT_SHA_RE = /^[0-9a-fA-F]{40}$/;

export function useAnalyze(options: UseAnalyzeOptions = {}) {
  const { navigateOnSuccess = true } = options;
  const navigate = useNavigate();
  const { recordSuccess } = useWorkspace();
  const controllerRef = useRef<AbortController | null>(null);
  const inFlightRef = useRef(false);
  const [isPending, setIsPending] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  const [data, setData] = useState<AnalyzeApiResponse | null>(null);
  const [activeRequest, setActiveRequest] =
    useState<Required<AnalyzeApiRequest> | null>(null);

  useEffect(() => {
    return () => {
      controllerRef.current?.abort();
      inFlightRef.current = false;
    };
  }, []);

  const cancel = useCallback(() => {
    controllerRef.current?.abort();
    controllerRef.current = null;
    inFlightRef.current = false;
    setIsPending(false);
    setActiveRequest(null);
  }, []);

  const resetError = useCallback(() => {
    setError(null);
  }, []);

  const run = useCallback(
    async (
      request: Required<AnalyzeApiRequest>,
      githubMeta?: GitHubHistoryMeta,
    ) => {
      // Prevent duplicate submissions caused by rapid repeated clicks.
      if (inFlightRef.current) {
        return null;
      }
      inFlightRef.current = true;

      const controller = new AbortController();
      controllerRef.current = controller;

      const normalized: Required<AnalyzeApiRequest> = {
        repo_path: request.repo_path.trim(),
        base_ref: request.base_ref.trim(),
        target_ref: request.target_ref.trim(),
        include_graph: request.include_graph,
        include_risk: request.include_graph ? request.include_risk : false,
      };

      setIsPending(true);
      setError(null);
      setActiveRequest(normalized);

      try {
        let result: AnalyzeApiResponse;
        let recordedGitHubMeta: GitHubHistoryMeta | undefined = githubMeta;

        if (githubMeta || isGitHubUrl(normalized.repo_path)) {
          if (githubMeta) {
            result = await analyzeGitHubRepo(
              {
                owner: githubMeta.owner,
                repo: githubMeta.repo,
                branch: githubMeta.branch,
                base_sha: githubMeta.base_sha,
                target_sha: githubMeta.target_sha,
                include_graph: normalized.include_graph,
                include_risk: normalized.include_risk,
              },
              controller.signal,
            );
          } else {
            const parsed = parseGitHubRepoUrl(normalized.repo_path);
            if (!parsed) {
              throw new ApiError({
                status: 400,
                code: "INVALID_GITHUB_REQUEST",
                message:
                  "Only https://github.com/<owner>/<repo> URLs are supported for GitHub re-analysis.",
              });
            }
            const discovery = await discoverGitHubRepo(
              { repo_url: parsed.html_url },
              controller.signal,
            );
            if (controllerRef.current !== controller) {
              return null;
            }
            const hasExplicitShas =
              COMMIT_SHA_RE.test(normalized.base_ref) &&
              COMMIT_SHA_RE.test(normalized.target_ref);
            const resolvedBase = hasExplicitShas
              ? normalized.base_ref
              : discovery.auto_comparison?.base_commit.hash ?? "";
            const resolvedTarget = hasExplicitShas
              ? normalized.target_ref
              : discovery.auto_comparison?.target_commit.hash ?? "";

            if (!resolvedBase || !resolvedTarget) {
              throw new ApiError({
                status: 400,
                code: "GITHUB_PARENT_SELECTION_REQUIRED",
                message:
                  "This GitHub commit requires explicit branch or parent selection in Workspace before re-running.",
              });
            }

            recordedGitHubMeta = {
              owner: parsed.owner,
              repo: parsed.repo,
              branch: discovery.selected_branch,
              base_sha: resolvedBase,
              target_sha: resolvedTarget,
            };
            result = await analyzeGitHubRepo(
              {
                ...recordedGitHubMeta,
                include_graph: normalized.include_graph,
                include_risk: normalized.include_risk,
              },
              controller.signal,
            );
          }
        } else {
          result = await analyzeRepository(normalized, controller.signal);
        }

        if (controllerRef.current !== controller) {
          return null;
        }
        setData(result);
        recordSuccess(
          recordedGitHubMeta
            ? {
                ...normalized,
                base_ref: recordedGitHubMeta.base_sha,
                target_ref: recordedGitHubMeta.target_sha,
              }
            : normalized,
          result,
          recordedGitHubMeta,
        );
        if (navigateOnSuccess) {
          navigate("/results");
        }
        return result;
      } catch (err) {
        if (controllerRef.current === controller) {
          if (err instanceof ApiError) {
            setError(err);
          } else {
            setError(
              new ApiError({
                status: 0,
                code: "UNKNOWN_ERROR",
                message:
                  err instanceof Error
                    ? err.message
                    : "An unexpected error occurred during analysis.",
              }),
            );
          }
        }
        return null;
      } finally {
        if (controllerRef.current === controller) {
          controllerRef.current = null;
          inFlightRef.current = false;
          setIsPending(false);
          setActiveRequest(null);
        }
      }
    },
    [navigate, navigateOnSuccess, recordSuccess],
  );

  return {
    run,
    cancel,
    resetError,
    isPending,
    error,
    data,
    activeRequest,
  };
}
