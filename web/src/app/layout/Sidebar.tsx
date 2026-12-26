import {
  Activity,
  FileCode2,
  FolderGit2,
  GitGraph,
  History,
  LayoutDashboard,
  ShieldAlert,
  Sparkles,
  Webhook,
  X,
} from "lucide-react";
import { NavLink } from "react-router-dom";
import { HealthBadge } from "@/components/shared/HealthBadge";
import { useWorkspace } from "@/context/WorkspaceContext";
import { cn } from "@/lib/utils";

export interface NavItem {
  to: string;
  label: string;
  icon: typeof LayoutDashboard;
  group: "Overview" | "Intelligence" | "Records";
  end?: boolean;
}

export const NAV_ITEMS: NavItem[] = [
  {
    to: "/",
    label: "Dashboard",
    icon: LayoutDashboard,
    group: "Overview",
    end: true,
  },
  {
    to: "/workspace",
    label: "Analyze Repo",
    icon: FolderGit2,
    group: "Overview",
  },
  {
    to: "/risk",
    label: "Risk Intelligence",
    icon: ShieldAlert,
    group: "Intelligence",
  },
  {
    to: "/results",
    label: "Change Results",
    icon: Activity,
    group: "Intelligence",
  },
  {
    to: "/explorer",
    label: "Dependency Graph",
    icon: GitGraph,
    group: "Intelligence",
  },
  {
    to: "/automation",
    label: "Automation",
    icon: Webhook,
    group: "Intelligence",
  },
  {
    to: "/evidence",
    label: "Code Evidence",
    icon: FileCode2,
    group: "Records",
  },
  { to: "/history", label: "History", icon: History, group: "Records" },
];

const GROUPS: NavItem["group"][] = ["Overview", "Intelligence", "Records"];

interface SidebarProps {
  open: boolean;
  onClose: () => void;
}

export function Sidebar({ open, onClose }: SidebarProps) {
  const { activeResult } = useWorkspace();
  const repoShort = activeResult
    ? activeResult.metadata.repo_path
        .replace(/\\/g, "/")
        .replace(/^https:\/\/github\.com\//i, "")
    : null;

  return (
    <>
      {open && (
        <div
          className="fixed inset-0 z-40 bg-indigo-950/30 backdrop-blur-[3px] lg:hidden"
          onClick={onClose}
          aria-hidden="true"
        />
      )}

      <aside
        className={cn(
          "fixed inset-y-0 left-0 z-50 flex w-[248px] flex-col border-r border-border-subtle bg-white/95 backdrop-blur-xl transition-transform duration-200 ease-out lg:static lg:translate-x-0",
          open ? "translate-x-0" : "-translate-x-full",
        )}
      >
        {/* Signature Brand Header */}
        <div className="flex h-16 items-center justify-between border-b border-border-subtle px-4">
          <NavLink
            to="/"
            onClick={onClose}
            className="group flex items-center gap-3"
          >
            <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-[#3730a3] via-[#6d28d9] to-[#0891b2] text-white shadow-md shadow-violet-600/25 transition-transform duration-200 group-hover:scale-105">
              <Sparkles className="h-4 w-4" />
            </div>
            <div className="leading-tight">
              <div className="bg-gradient-to-r from-[#2e2678] to-[#7c3aed] bg-clip-text text-[15px] font-bold tracking-tight text-transparent">
                ChangeLens
              </div>
              <div className="text-[10.5px] font-medium text-ink-subtle">
                Impact Intelligence
              </div>
            </div>
          </NavLink>

          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1.5 text-ink-muted transition-colors hover:bg-surface-elevated hover:text-ink lg:hidden"
            aria-label="Close navigation menu"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Grouped Navigation */}
        <nav className="flex-1 space-y-5 overflow-y-auto px-3 py-4">
          {GROUPS.map((group) => (
            <div key={group} className="space-y-1">
              <div className="px-2.5 pb-1 text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-subtle">
                {group}
              </div>
              {NAV_ITEMS.filter((item) => item.group === group).map(
                ({ to, label, icon: Icon, end }) => (
                  <NavLink
                    key={to}
                    to={to}
                    end={end}
                    onClick={onClose}
                    className={({ isActive }) =>
                      cn(
                        "group relative flex items-center gap-2.5 rounded-xl px-2.5 py-2 text-[13px] transition-all duration-150",
                        isActive
                          ? "bg-gradient-to-r from-indigo-50 to-violet-50/70 font-semibold text-[#3730a3] shadow-[inset_0_0_0_1px_rgba(124,58,237,0.16)]"
                          : "font-medium text-ink-muted hover:bg-surface-elevated/70 hover:text-ink",
                      )
                    }
                  >
                    {({ isActive }) => (
                      <>
                        {isActive && (
                          <span
                            aria-hidden="true"
                            className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-gradient-to-b from-[#3730a3] to-[#7c3aed]"
                          />
                        )}
                        <Icon
                          className={cn(
                            "h-4 w-4 shrink-0 transition-colors",
                            isActive
                              ? "text-[#6d28d9]"
                              : "text-ink-subtle group-hover:text-[#3730a3]",
                          )}
                        />
                        <span>{label}</span>
                      </>
                    )}
                  </NavLink>
                ),
              )}
            </div>
          ))}
        </nav>

        {/* Active repo context + single subtle status footer */}
        <div className="space-y-2.5 border-t border-border-subtle bg-gradient-to-b from-white to-[#f6f5fc] p-3.5">
          {repoShort && (
            <div className="rounded-lg border border-indigo-100 bg-indigo-50/60 px-2.5 py-2">
              <div className="text-[9.5px] font-semibold uppercase tracking-wider text-indigo-700">
                Active Repository
              </div>
              <div className="mt-0.5 truncate font-mono text-[11px] font-medium text-ink">
                {repoShort}
              </div>
            </div>
          )}
          <div className="flex items-center justify-between">
            <HealthBadge />
          </div>
        </div>
      </aside>
    </>
  );
}
