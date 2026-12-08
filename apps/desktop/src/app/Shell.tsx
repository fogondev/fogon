import { Outlet } from "react-router";
import { Sidebar } from "./Sidebar.tsx";

/** The window's frame: the sidebar and the routed screen. */
export function Shell() {
  return (
    <div className="flex h-screen bg-surface-background text-ink-foreground">
      <Sidebar />
      <div className="min-w-0 flex-1 overflow-auto">
        <Outlet />
      </div>
    </div>
  );
}
