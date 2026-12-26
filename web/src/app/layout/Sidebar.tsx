import {
  Activity,
  FileCode2,
  FolderGit2,
  GitGraph,
  History,
  LayoutDashboard,
  ShieldAlert,
  Sparkles,
  X,
} from "lucide-react";
import { NavLink } from "react-router-dom";
import { HealthBadge } from "@/components/shared/HealthBadge";
import { cn } from "@/lib/utils";

export interface NavItem {
  to: string;
  label: string;
  icon: typeof LayoutDashboard;
  accent: string;
  end?: boolean;
}

export const NAV_ITEMS: NavItem[] = [
  {
    to: "/",
    label: "Dashboard",
    icon: LayoutDashboard,
    accent: "text-violet-accent",
    end: true,
  },
  {
    to: "/workspace",
    label: "Workspace",
    icon: FolderGit2,
    accent: "text-cyan-accent",
  },
  {
    to: "/results",
    label: "Results",
    icon: Activity,
    accent: "text-blue-accent",
  },
  {
    to: "/explorer",
    label: "Dependency Graph",
    icon: GitGraph,
    accent: "text-cyan-accent",
  },
  {
    to: "/risk",
    label: "Risk Intelligence",
    icon: ShieldAlert,
    accent: "text-amber-accent",
  },
  {
    to: "/evidence",
    label: "Code Evidence",
    icon: FileCode2,
    accent: "text-emerald-accent",
  },
  {
    to: "/history",
    label: "History",
    icon: History,
    accent: "text-ink-muted",
  },
];

interface SidebarProps {
  open: boolean;
  onClose: () => void;
}

export function Sidebar({ open, onClose }: SidebarProps) {
  return (
    <>
      {/* Mobile backdrop */}
      {open && (
        <div
          className="fixed inset-0 z-40 bg-black/60 backdrop-blur-xs lg:hidden"
          onClick={onClose}
          aria-hidden="true"
        />
      )}

      <aside
        className={cn(
          "fixed inset-y-0 left-0 z-50 flex w-64 flex-col border-r border-border-subtle bg-surface/95 backdrop-blur-xl transition-transform duration-200 ease-out lg:static lg:translate-x-0",
          open ? "translate-x-0" : "-translate-x-full",
        )}
      >
        {/* Brand header */}
        <div className="flex h-16 items-center justify-between border-b border-border-subtle px-5">
          <NavLink to="/" onClick={onClose} className="flex items-center gap-3">
            <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-violet-accent to-cyan-accent/80 p-0.5 shadow-lg shadow-violet-accent/25">
              <div className="flex h-full w-full items-center justify-center rounded-[10px] bg-canvas">
                <Sparkles className="h-4 w-4 text-cyan-accent" />
              </div>
            </div>
            <div className="leading-tight">
              <div className="text-sm font-semibold tracking-tight text-ink">
                ChangeLens
              </div>
              <div className="text-[11px] text-ink-subtle">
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

        {/* Navigation links */}
        <nav className="flex-1 space-y-1 overflow-y-auto px-3 py-4">
          <div className="px-3 pb-2 text-[10px] font-semibold uppercase tracking-[0.14em] text-ink-subtle">
            Workspace
          </div>
          {NAV_ITEMS.map(({ to, label, icon: Icon, accent, end }) => (
            <NavLink
              key={to}
              to={to}
              end={end}
              onClick={onClose}
              className={({ isActive }) =>
                cn(
                  "group relative flex items-center gap-3 rounded-lg px-3 py-2.5 text-sm font-medium transition-all duration-150",
                  isActive
                    ? "bg-surface-elevated text-ink shadow-xs ring-1 ring-border-subtle"
                    : "text-ink-muted hover:bg-surface-elevated/50 hover:text-ink",
                )
              }
            >
              {({ isActive }) => (
                <>
                  {isActive && (
                    <span className="absolute left-0 top-2 bottom-2 w-0.5 rounded-r bg-gradient-to-b from-violet-accent to-cyan-accent" />
                  )}
                  <Icon
                    className={cn(
                      "h-4 w-4 shrink-0 transition-colors",
                      isActive
                        ? accent
                        : "text-ink-subtle group-hover:text-ink-secondary",
                    )}
                  />
                  <span>{label}</span>
                </>
              )}
            </NavLink>
          ))}
        </nav>

        {/* Bottom live backend status */}
        <div className="border-t border-border-subtle p-4">
          <div className="rounded-xl border border-border-subtle bg-canvas/70 p-3">
            <div className="mb-2 text-[10px] font-semibold uppercase tracking-[0.12em] text-ink-subtle">
              Backend Server
            </div>
            <HealthBadge />
            <p className="mt-2 font-mono text-[10px] leading-relaxed text-ink-subtle">
              Proxy: /health · /api
            </p>
          </div>
        </div>
      </aside>
    </>
  );
}
