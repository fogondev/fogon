import { IconButton } from "@fogon/ui";
import { Activity, ChefHat, Flame, MessageCircle, Soup, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";
import { NavLink } from "react-router";
import { OpenFolderButton } from "./OpenFolder.tsx";
import { type ProjectEntry, useProjects } from "./projects.tsx";
import { RemoveProjectDialog } from "./RemoveProject.tsx";

const SECTIONS: { to: string; label: string; icon: ReactNode }[] = [
  { to: "/service", label: "Service", icon: <Soup size={16} strokeWidth={1.75} aria-hidden /> },
  { to: "/line", label: "The line", icon: <Flame size={16} strokeWidth={1.75} aria-hidden /> },
  {
    to: "/activity",
    label: "Activity",
    icon: <Activity size={16} strokeWidth={1.75} aria-hidden />,
  },
  { to: "/brigade", label: "Brigade", icon: <ChefHat size={16} strokeWidth={1.75} aria-hidden /> },
];

const LINK = ({ isActive }: { isActive: boolean }) =>
  `flex min-w-0 flex-1 items-center gap-2 rounded-control px-3 py-1.5 text-body ${
    isActive ? "bg-surface-raised text-ink-foreground" : "text-ink-muted hover:bg-surface-raised"
  }`;

function ProjectRow({ project, onRemove }: { project: ProjectEntry; onRemove: () => void }) {
  return (
    <li className="flex items-center gap-1">
      <NavLink to={`/chat/${project.name}`} className={LINK}>
        <MessageCircle size={16} strokeWidth={1.75} aria-hidden className="shrink-0" />
        <span className="truncate">{project.name}</span>
        {project.chat ? null : <span className="text-label text-ink-faint">not synced</span>}
      </NavLink>
      {project.source === "folder" ? (
        <IconButton label={`Remove project ${project.name}`} size="sm" onClick={onRemove}>
          <Trash2 size={14} strokeWidth={1.75} aria-hidden />
        </IconButton>
      ) : null}
    </li>
  );
}

/** The left navigation: the projects (one chat each), the sections and the kitchen's state in the footer. */
export function Sidebar() {
  const projects = useProjects();
  const [removing, setRemoving] = useState<string | null>(null);
  return (
    <aside className="flex w-60 shrink-0 flex-col gap-3 border-r border-surface-border bg-surface-sidebar p-3">
      <div className="px-2 py-3 font-semibold text-title">Fogón</div>
      <nav aria-label="Projects" className="flex flex-col gap-1">
        <div className="flex items-center justify-between px-2 text-label text-ink-faint">
          Projects
        </div>
        <ul className="flex flex-col gap-1">
          {(projects.data?.projects ?? []).map((project) => (
            <ProjectRow
              key={project.name}
              project={project}
              onRemove={() => setRemoving(project.name)}
            />
          ))}
        </ul>
        <OpenFolderButton size="sm">Open folder…</OpenFolderButton>
      </nav>
      <nav aria-label="Main" className="flex flex-1 flex-col gap-1">
        {SECTIONS.map((section) => (
          <NavLink key={section.to} to={section.to} className={LINK}>
            {section.icon}
            {section.label}
          </NavLink>
        ))}
      </nav>
      <div className="px-2 py-3 text-label text-ink-faint">Embers</div>
      {removing === null ? null : (
        <RemoveProjectDialog name={removing} onClose={() => setRemoving(null)} />
      )}
    </aside>
  );
}
