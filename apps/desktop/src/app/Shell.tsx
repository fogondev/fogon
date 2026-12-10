import { TooltipProvider } from "@fogon/ui";
import { useEffect } from "react";
import { Navigate, Outlet, useLocation } from "react-router";
import { Banners } from "./Banners.tsx";
import { useConnectionState } from "./connection.tsx";
import { Sidebar } from "./Sidebar.tsx";
import { isSidebarShortcut, useSidebarLayout } from "./sidebar-layout.ts";

/**
 * The window's frame: the sidebar and the routed screen. In setup mode only the welcome screen is reachable.
 *
 * The screen gets a column as tall as the window minus the banners. A screen built on `Page` fills it and scrolls
 * its own body; any other screen grows and this column scrolls it.
 */
export function Shell() {
  const state = useConnectionState();
  const { pathname } = useLocation();
  const layout = useSidebarLayout();
  const { toggle } = layout;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (isSidebarShortcut(event)) {
        event.preventDefault();
        toggle();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [toggle]);

  if (state.kind === "connected" && state.setupMode && pathname !== "/welcome") {
    return <Navigate to="/welcome" replace />;
  }
  return (
    <TooltipProvider>
      <div className="flex h-screen bg-surface-background text-ink-foreground">
        <Sidebar layout={layout} />
        <div className="flex min-w-0 flex-1 flex-col">
          <Banners />
          <div data-shell-content className="min-h-0 flex-1 overflow-y-auto">
            <Outlet />
          </div>
        </div>
      </div>
    </TooltipProvider>
  );
}
