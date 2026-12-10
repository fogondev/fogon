import { FogonMark } from "@fogon/brand";
import { IconButton } from "@fogon/ui";
import { Activity, ChefHat, Flame, FolderPlus, Plus, Soup, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";
import { NavLink } from "react-router";
import { KitchenEmber } from "./KitchenEmber.tsx";
import { OpenFolderButton } from "./OpenFolder.tsx";
import { type ProjectEntry, useProjects } from "./projects.tsx";
import { RemoveProjectDialog } from "./RemoveProject.tsx";

const ICON = { size: 16, strokeWidth: 1.75, "aria-hidden": true } as const;

const SECTIONS: { to: string; label: string; icon: ReactNode }[] = [
  { to: "/service", label: "Service", icon: <Soup {...ICON} /> },
  { to: "/line", label: "The line", icon: <Flame {...ICON} /> },
  { to: "/activity", label: "Activity", icon: <Activity {...ICON} /> },
  { to: "/brigade", label: "Brigade", icon: <ChefHat {...ICON} /> },
];

/** One row of the sidebar: 32 px, quiet until hovered, raised when it is the current page. */
const ROW =
  "flex h-8 items-center gap-2.5 rounded-control px-2 text-body-sm transition-colors duration-150 focus-visible:outline-offset-[-2px]";
const row = ({ isActive }: { isActive: boolean }) =>
  `${ROW} ${
    isActive
      ? "bg-surface-raised font-medium text-ink-foreground"
      : "text-ink-muted hover:bg-surface-raised hover:text-ink-foreground"
  }`;

/** The heading of a group, with an optional action on its right. */
function GroupLabel({ children, action }: { children: string; action?: ReactNode }) {
  return (
    <div className="flex h-7 items-center justify-between pr-0.5 pl-2">
      <span aria-hidden className="text-label font-medium text-ink-faint">
        {children}
      </span>
      {action}
    </div>
  );
}

/** A project's mark: its initial on a small tile; the lit project (the open chat) burns in the fire color. */
function Monogram({ name, active }: { name: string; active: boolean }) {
  return (
    <span
      aria-hidden
      className={`grid size-5 shrink-0 place-items-center rounded-chip text-caption font-semibold uppercase transition-colors duration-150 ${
        active
          ? "bg-primary text-primary-foreground"
          : "bg-surface-raised text-ink-muted ring-1 ring-surface-border ring-inset"
      }`}
    >
      {name.charAt(0)}
    </span>
  );
}

function ProjectRow({ project, onRemove }: { project: ProjectEntry; onRemove: () => void }) {
  const removable = project.source === "folder";
  return (
    <li className="group/row relative">
      <NavLink
        to={`/chat/${project.name}`}
        className={(state) => `${row(state)} ${removable ? "pr-8" : ""}`}
      >
        {({ isActive }) => (
          <>
            <Monogram name={project.name} active={isActive} />
            <span className="min-w-0 flex-1 truncate">{project.name}</span>
            {project.chat ? null : (
              <span
                className="grid size-4 shrink-0 place-items-center"
                title="Not synced with Multica yet: it has no chat"
              >
                <span className="size-1.5 rounded-full bg-status-warning" />
                <span className="sr-only">not synced</span>
              </span>
            )}
          </>
        )}
      </NavLink>
      {removable ? (
        <IconButton
          label={`Remove project ${project.name}`}
          size="xs"
          onClick={onRemove}
          className="absolute top-1 right-1 opacity-100 transition-opacity duration-150 focus-visible:opacity-100 [@media(hover:hover)_and_(pointer:fine)]:opacity-0 [@media(hover:hover)_and_(pointer:fine)]:group-hover/row:opacity-100"
        >
          <Trash2 size={14} strokeWidth={1.75} aria-hidden />
        </IconButton>
      ) : null}
    </li>
  );
}

/** The left navigation: the projects (one chat each), the kitchen's sections and its Ember in the footer. */
export function Sidebar() {
  const projects = useProjects();
  const [removing, setRemoving] = useState<string | null>(null);
  const list = projects.data?.projects ?? [];
  return (
    <aside className="flex w-60 shrink-0 flex-col border-r border-surface-border bg-surface-sidebar">
      <div className="flex items-center gap-2 px-4 pt-4 pb-3">
        <FogonMark size={20} />
        <span className="font-semibold text-body-lg text-ink-foreground tracking-tight">Fogón</span>
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-2 pt-1 pb-3">
        <nav aria-label="Projects" className="flex flex-col">
          <GroupLabel
            action={
              <OpenFolderButton
                variant="ghost"
                size="xs"
                icon={{
                  node: <Plus size={14} strokeWidth={1.75} aria-hidden />,
                  label: "Open folder…",
                }}
              />
            }
          >
            Projects
          </GroupLabel>
          {list.length === 0 && projects.isSuccess ? (
            <OpenFolderButton variant="ghost" size="sm">
              <FolderPlus {...ICON} />
              Open a folder
            </OpenFolderButton>
          ) : (
            <ul className="flex flex-col gap-px">
              {list.map((project) => (
                <ProjectRow
                  key={project.name}
                  project={project}
                  onRemove={() => setRemoving(project.name)}
                />
              ))}
            </ul>
          )}
        </nav>
        <nav aria-label="Kitchen" className="flex flex-col">
          <GroupLabel>Kitchen</GroupLabel>
          <ul className="flex flex-col gap-px">
            {SECTIONS.map((section) => (
              <li key={section.to}>
                <NavLink to={section.to} className={row}>
                  <span className="grid size-5 shrink-0 place-items-center">{section.icon}</span>
                  {section.label}
                </NavLink>
              </li>
            ))}
          </ul>
        </nav>
      </div>
      <div className="border-t border-surface-border px-2 py-2">
        <KitchenEmber />
      </div>
      {removing === null ? null : (
        <RemoveProjectDialog name={removing} onClose={() => setRemoving(null)} />
      )}
    </aside>
  );
}
