import { useState } from "react";
import { Outlet, useLocation } from "react-router-dom";
import { Sidebar } from "@/app/layout/Sidebar";
import { TopBar } from "@/app/layout/TopBar";
import { EvidenceDrawer } from "@/components/evidence/EvidenceDrawer";
import { useWorkspace } from "@/context/WorkspaceContext";

export function AppShell() {
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const { pathname } = useLocation();
  const { selectedEvidence, closeEvidence } = useWorkspace();

  return (
    <div className="flex min-h-screen w-full text-ink">
      <Sidebar open={sidebarOpen} onClose={() => setSidebarOpen(false)} />

      <div className="flex min-w-0 flex-1 flex-col">
        <TopBar onOpenSidebar={() => setSidebarOpen(true)} />
        <main className="grid-backdrop flex-1 px-4 py-6 sm:px-6 lg:px-8">
          <div key={pathname} className="cl-page-enter mx-auto w-full max-w-7xl">
            <Outlet />
          </div>
        </main>
      </div>

      <EvidenceDrawer evidence={selectedEvidence} onClose={closeEvidence} />
    </div>
  );
}
