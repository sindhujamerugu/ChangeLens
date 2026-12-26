import { lazy, Suspense, type ReactNode } from "react";
import { createBrowserRouter } from "react-router-dom";
import { AppShell } from "@/app/layout/AppShell";
import { RouteFallback } from "@/components/shared/RouteFallback";

const DashboardPage = lazy(() =>
  import("@/pages/DashboardPage").then((m) => ({ default: m.DashboardPage })),
);
const WorkspacePage = lazy(() =>
  import("@/pages/WorkspacePage").then((m) => ({ default: m.WorkspacePage })),
);
const ResultsPage = lazy(() =>
  import("@/pages/ResultsPage").then((m) => ({ default: m.ResultsPage })),
);
const ExplorerPage = lazy(() =>
  import("@/pages/ExplorerPage").then((m) => ({ default: m.ExplorerPage })),
);
const RiskPage = lazy(() =>
  import("@/pages/RiskPage").then((m) => ({ default: m.RiskPage })),
);
const EvidencePage = lazy(() =>
  import("@/pages/EvidencePage").then((m) => ({ default: m.EvidencePage })),
);
const HistoryPage = lazy(() =>
  import("@/pages/HistoryPage").then((m) => ({ default: m.HistoryPage })),
);
const AutomationPage = lazy(() =>
  import("@/pages/AutomationPage").then((m) => ({ default: m.AutomationPage })),
);

function withSuspense(node: ReactNode) {
  return <Suspense fallback={<RouteFallback />}>{node}</Suspense>;
}

export const router = createBrowserRouter([
  {
    path: "/",
    element: <AppShell />,
    children: [
      { index: true, element: withSuspense(<DashboardPage />) },
      { path: "workspace", element: withSuspense(<WorkspacePage />) },
      { path: "results", element: withSuspense(<ResultsPage />) },
      { path: "explorer", element: withSuspense(<ExplorerPage />) },
      { path: "risk", element: withSuspense(<RiskPage />) },
      { path: "evidence", element: withSuspense(<EvidencePage />) },
      { path: "automation", element: withSuspense(<AutomationPage />) },
      { path: "history", element: withSuspense(<HistoryPage />) },
    ],
  },
]);
