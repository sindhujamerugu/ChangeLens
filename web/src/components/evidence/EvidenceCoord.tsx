import { Check, Copy, MapPin } from "lucide-react";
import { useState } from "react";
import type { CallSiteDto } from "@/types/api";
import { cn } from "@/lib/utils";

interface EvidenceCoordProps {
  file: string;
  startLine?: number;
  startCol?: number;
  endLine?: number;
  endCol?: number;
  className?: string;
}

export function formatCoordText({
  file,
  startLine,
  startCol,
  endLine,
  endCol,
}: Omit<EvidenceCoordProps, "className">): string {
  if (startLine === undefined) {
    return file;
  }
  if (startCol !== undefined) {
    return `${file}:${startLine}:${startCol}`;
  }
  if (endLine !== undefined && endLine !== startLine) {
    return `${file}:${startLine}-${endLine}`;
  }
  if (endCol !== undefined) {
    return `${file}:${startLine}:${endCol}`;
  }
  return `${file}:${startLine}`;
}

export function EvidenceCoord({
  file,
  startLine,
  startCol,
  endLine,
  endCol,
  className,
}: EvidenceCoordProps) {
  const [copied, setCopied] = useState(false);
  const coord = formatCoordText({ file, startLine, startCol, endLine, endCol });
  const spanTitle =
    endLine !== undefined
      ? `Span: line ${startLine ?? "?"}${startCol !== undefined ? `:${startCol}` : ""} – line ${endLine}${endCol !== undefined ? `:${endCol}` : ""} (click to copy)`
      : "Click to copy coordinate";

  const handleCopy = async (e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await navigator.clipboard.writeText(coord);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1400);
    } catch {
      // Clipboard may be unavailable in restricted contexts.
    }
  };

  return (
    <button
      type="button"
      onClick={handleCopy}
      title={spanTitle}
      className={cn(
        "group inline-flex max-w-full items-center gap-1.5 rounded-md border border-border-subtle bg-canvas/85 px-2 py-0.5 font-mono text-[11px] text-cyan-200 transition-colors hover:border-cyan-accent/45 hover:bg-canvas",
        className,
      )}
    >
      <MapPin className="h-3 w-3 shrink-0 text-cyan-accent/80" />
      <span className="truncate">{coord}</span>
      {copied ? (
        <Check className="h-3 w-3 shrink-0 text-emerald-accent" />
      ) : (
        <Copy className="h-3 w-3 shrink-0 text-ink-subtle opacity-60 transition-opacity group-hover:opacity-100" />
      )}
    </button>
  );
}

export function CallSiteCoord({
  callSite,
  className,
}: {
  callSite: CallSiteDto;
  className?: string;
}) {
  return (
    <EvidenceCoord
      file={callSite.file}
      startLine={callSite.start_line}
      startCol={callSite.start_col}
      endLine={callSite.end_line}
      endCol={callSite.end_col}
      className={className}
    />
  );
}
