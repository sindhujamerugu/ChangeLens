import { ArrowRight, GitCompareArrows, Menu } from "lucide-react";
import { Link, useLocation } from "react-router-dom";
import { NAV_ITEMS } from "@/app/layout/Sidebar";
import { useWorkspace } from "@/context/WorkspaceContext";

interface TopBarProps {
  onOpenSidebar: () => void;
}

export function TopBar({ onOpenSidebar }: TopBarProps) {
  const { pathname } = useLocation();
  const { activeResult } = useWorkspace();
  const activeItem =
    NAV_ITEMS.find((item) =>
      item.end ? pathname === item.to : pathname.startsWith(item.to),
    ) ?? NAV_ITEMS[0];

  const repoLabel = activeResult
    ? activeResult.metadata.repo_path
        .replace(/\\/g, "/")
        .replace(/^https:\/\/github\.com\//i, "")
    : null;

  return (
    <header className="glass-panel sticky top-0 z-30 flex h-16 shrink-0 items-center justify-between gap-4 border-x-0 border-t-0 px-4 sm:px-6 lg:px-8">
      <div className="flex min-w-0 items-center gap-3">
        <button
          type="button"
          onClick={onOpenSidebar}
          className="rounded-lg border border-border-subtle bg-white p-1.5 text-ink-muted transition-colors hover:border-border-strong hover:text-ink lg:hidden"
          aria-label="Open navigation menu"
        >
          <Menu className="h-4 w-4" />
        </button>

        <div className="flex min-w-0 items-center gap-2 text-sm">
          <span className="hidden text-ink-subtle sm:inline">ChangeLens</span>
          <span className="hidden text-border-strong sm:inline">/</span>
          <h1 className="truncate font-semibold tracking-tight text-ink">
            {activeItem.label}
          </h1>
        </div>
      </div>

      <div className="flex items-center gap-2.5">
        {activeResult && repoLabel && (
          <div
            className="hidden items-center gap-2 rounded-full border border-teal-200 bg-teal-50/80 px-3 py-1 text-xs md:inline-flex"
            title={`${activeResult.metadata.repo_path} (${activeResult.metadata.base_ref} → ${activeResult.metadata.target_ref})`}
          >
            <GitCompareArrows className="h-3.5 w-3.5 text-teal-600" />
            <span className="max-w-[180px] truncate font-medium text-teal-900">
              {repoLabel}
            </span>
            <span className="font-mono text-[10.5px] text-teal-700">
              {activeResult.metadata.base_ref.slice(0, 7)} →{" "}
              {activeResult.metadata.target_ref.slice(0, 7)}
            </span>
          </div>
        )}

        {pathname !== "/workspace" && (
          <Link
            to="/workspace"
            className="cta-gradient inline-flex items-center gap-1.5 rounded-lg px-3.5 py-1.5 text-xs font-semibold"
          >
            <span>Analyze</span>
            <ArrowRight className="h-3.5 w-3.5" />
          </Link>
        )}
      </div>
    </header>
  );
}
