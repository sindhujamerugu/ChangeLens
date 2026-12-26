import { useCallback, useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useWorkspace } from "@/context/WorkspaceContext";
import { ApiError, analyzeRepository } from "@/lib/api-client";
import type { AnalyzeApiRequest, AnalyzeApiResponse } from "@/types/api";

interface UseAnalyzeOptions {
  /** Navigate to /results automatically only after a successful response. */
  navigateOnSuccess?: boolean;
}

export function useAnalyze(options: UseAnalyzeOptions = {}) {
  const { navigateOnSuccess = true } = options;
  const navigate = useNavigate();
  const { recordSuccess } = useWorkspace();
  const controllerRef = useRef<AbortController | null>(null);
  const [isPending, setIsPending] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  const [data, setData] = useState<AnalyzeApiResponse | null>(null);
  const [activeRequest, setActiveRequest] =
    useState<Required<AnalyzeApiRequest> | null>(null);

  useEffect(() => {
    return () => {
      controllerRef.current?.abort();
    };
  }, []);

  const cancel = useCallback(() => {
    controllerRef.current?.abort();
    controllerRef.current = null;
  }, []);

  const resetError = useCallback(() => {
    setError(null);
  }, []);

  const run = useCallback(
    async (request: Required<AnalyzeApiRequest>) => {
      controllerRef.current?.abort();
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
        const result = await analyzeRepository(normalized, controller.signal);
        if (controllerRef.current !== controller) {
          return null;
        }
        setData(result);
        recordSuccess(normalized, result);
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
