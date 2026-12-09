import { Navigate, Outlet, useLocation } from "react-router";
import { Banners } from "./Banners.tsx";
import { useConnectionState } from "./connection.tsx";
import { Sidebar } from "./Sidebar.tsx";

/** The window's frame: the sidebar and the routed screen. In setup mode only the welcome screen is reachable. */
export function Shell() {
  const state = useConnectionState();
  const { pathname } = useLocation();
  if (state.kind === "connected" && state.setupMode && pathname !== "/welcome") {
    return <Navigate to="/welcome" replace />;
  }
  return (
    <div className="flex h-screen bg-surface-background text-ink-foreground">
      <Sidebar />
      <div className="min-w-0 flex-1 overflow-auto">
        <Banners />
        <Outlet />
      </div>
    </div>
  );
}
