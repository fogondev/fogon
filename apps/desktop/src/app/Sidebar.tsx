import { Activity, ChefHat, Flame, MessageCircle, Soup, Stethoscope } from "lucide-react";
import type { ReactNode } from "react";
import { NavLink } from "react-router";
import { DEFAULT_PROJECT } from "./params.ts";

const SECTIONS: { to: string; label: string; icon: ReactNode }[] = [
  {
    to: `/chat/${DEFAULT_PROJECT}`,
    label: "Chat",
    icon: <MessageCircle size={16} strokeWidth={1.75} aria-hidden />,
  },
  { to: "/service", label: "Service", icon: <Soup size={16} strokeWidth={1.75} aria-hidden /> },
  { to: "/line", label: "The line", icon: <Flame size={16} strokeWidth={1.75} aria-hidden /> },
  {
    to: "/activity",
    label: "Activity",
    icon: <Activity size={16} strokeWidth={1.75} aria-hidden />,
  },
  { to: "/brigade", label: "Brigade", icon: <ChefHat size={16} strokeWidth={1.75} aria-hidden /> },
];

/** The left navigation: the five sections and the kitchen's state in the footer. */
export function Sidebar() {
  return (
    <aside className="flex w-60 shrink-0 flex-col border-r border-surface-border bg-surface-sidebar p-3">
      <div className="px-2 py-3 font-semibold text-title">Fogón</div>
      <nav aria-label="Main" className="flex flex-1 flex-col gap-1">
        {SECTIONS.map((section) => (
          <NavLink
            key={section.to}
            to={section.to}
            className={({ isActive }) =>
              `flex items-center gap-2 rounded-control px-3 py-1.5 text-body ${
                isActive
                  ? "bg-surface-raised text-ink-foreground"
                  : "text-ink-muted hover:bg-surface-raised"
              }`
            }
          >
            {section.icon}
            {section.label}
          </NavLink>
        ))}
      </nav>
      <NavLink
        to="/setup"
        className={({ isActive }) =>
          `mt-2 flex items-center gap-2 rounded-control border-t border-surface-border px-3 py-1.5 text-body-sm ${
            isActive ? "text-ink-foreground" : "text-ink-muted hover:bg-surface-raised"
          }`
        }
      >
        <Stethoscope size={16} strokeWidth={1.75} aria-hidden />
        Kitchen checks
      </NavLink>
      <div className="px-2 py-3 text-label text-ink-faint">Embers</div>
    </aside>
  );
}
