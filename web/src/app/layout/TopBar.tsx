import { GitCompareArrows, Menu } from "lucide-react";
import { useLocation } from "react-router-dom";
import { NAV_ITEMS } from "@/app/layout/Sidebar";
import { HealthBadge } from "@/components/shared/HealthBadge";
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
    ? activeResult.metadata.repo_path.replace(/\\/g, "/").split("/").pop() ||
      activeResult.metadata.repo_path
    : null;

  return (
    <header className="glass-panel sticky top-0 z-30 flex h-16 shrink-0 items-center justify-between gap-4 border-x-0 border-t-0 px-4 sm:px-6">
      <div className="flex min-w-0 items-center gap-3">
        <button
          type="button"
          onClick={onOpenSidebar}
          className="rounded-lg border border-border-subtle bg-surface-elevated/70 p-2 text-ink-muted transition-colors hover:text-ink lg:hidden"
          aria-label="Open navigation menu"
        >
          <Menu className="h-4 w-4" />
        </button>

        <div className="min-w-0">
          <h1 className="truncate text-sm font-semibold text-ink sm:text-base">
            {activeItem.label}
          </h1>
          <p className="hidden text-xs text-ink-subtle sm:block">
            Conservative static change-impact &amp; risk intelligence
          </p>
        </div>
      </div>

      <div className="flex items-center gap-2.5">
        {activeResult && repoLabel && (
          <div
            className="hidden items-center gap-2 rounded-full border border-border-subtle bg-surface-elevated/70 px-3 py-1 text-xs md:inline-flex"
            title={`${activeResult.metadata.repo_path} (${activeResult.metadata.base_ref} → ${activeResult.metadata.target_ref})`}
          >
            <GitCompareArrows className="h-3.5 w-3.5 text-cyan-accent" />
            <span className="max-w-[140px] truncate font-medium text-ink">
              {repoLabel}
            </span>
            <span className="font-mono text-[11px] text-ink-muted">
              {activeResult.metadata.base_ref} →{" "}
              {activeResult.metadata.target_ref}
            </span>
          </div>
        )}

        <HealthBadge compact className="sm:hidden" />
        <HealthBadge className="hidden sm:inline-flex" />
      </div>
    </header>
  );
}
