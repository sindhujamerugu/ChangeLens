import { AlertTriangle, Check, Copy, RotateCcw, XCircle } from "lucide-react";
import { useState } from "react";
import type { ApiError } from "@/lib/api-client";
import { errorHintForCode } from "@/lib/format";
import { cn } from "@/lib/utils";

interface ErrorPanelProps {
  error: ApiError;
  onDismiss?: () => void;
  onRetry?: () => void;
  className?: string;
}

export function ErrorPanel({
  error,
  onDismiss,
  onRetry,
  className,
}: ErrorPanelProps) {
  const [copied, setCopied] = useState(false);
  const hint = errorHintForCode(error.code);
  const isCancelled = error.isAborted;

  const handleCopyCode = async () => {
    try {
      await navigator.clipboard.writeText(
        `${error.status ? `HTTP ${error.status} ` : ""}${error.code}: ${error.message}`,
      );
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable in restricted contexts.
    }
  };

  return (
    <div
      role="alert"
      className={cn(
        "cl-page-enter rounded-2xl border p-5 shadow-xs",
        isCancelled
          ? "border-amber-200 bg-gradient-to-br from-amber-50 to-white text-amber-900"
          : "border-red-200 bg-gradient-to-br from-red-50 to-white text-red-900",
        className,
      )}
    >
      <div className="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex min-w-0 items-start gap-3">
          {isCancelled ? (
            <AlertTriangle className="mt-0.5 h-5 w-5 shrink-0 text-amber-accent" />
          ) : (
            <XCircle className="mt-0.5 h-5 w-5 shrink-0 text-rose-accent" />
          )}

          <div className="min-w-0 space-y-1.5">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm font-semibold">
                {isCancelled
                  ? "Analysis Cancelled"
                  : error.isNetworkError
                    ? "Backend Unreachable"
                    : "Analysis Request Failed"}
              </span>
              {error.status > 0 && (
                <span className="rounded-md border border-current/25 bg-zinc-900/5 px-1.5 py-0.5 font-mono text-[11px]">
                  HTTP {error.status}
                </span>
              )}
              <span className="rounded-md border border-current/25 bg-zinc-900/5 px-1.5 py-0.5 font-mono text-[11px]">
                {error.code}
              </span>
            </div>

            <p className="text-sm leading-relaxed opacity-90">{error.message}</p>

            {hint && (
              <p className="text-xs leading-relaxed opacity-75">{hint}</p>
            )}
          </div>
        </div>

        <div className="flex shrink-0 flex-wrap items-center gap-2">
          {!isCancelled && (
            <button
              type="button"
              onClick={handleCopyCode}
              className="inline-flex items-center gap-1.5 rounded-lg border border-current/20 bg-white/80 px-2.5 py-1.5 text-xs font-medium transition-colors hover:bg-white"
            >
              {copied ? (
                <>
                  <Check className="h-3.5 w-3.5" />
                  Copied
                </>
              ) : (
                <>
                  <Copy className="h-3.5 w-3.5" />
                  Copy Error
                </>
              )}
            </button>
          )}
          {onRetry && (
            <button
              type="button"
              onClick={onRetry}
              className="inline-flex items-center gap-1.5 rounded-lg border border-current/25 bg-white/80 px-2.5 py-1.5 text-xs font-medium transition-colors hover:bg-white"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              Retry
            </button>
          )}
          {onDismiss && (
            <button
              type="button"
              onClick={onDismiss}
              className="rounded-lg px-2 py-1.5 text-xs font-medium opacity-75 transition-opacity hover:opacity-100"
            >
              Dismiss
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
