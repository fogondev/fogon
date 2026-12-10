import { EmptyState, Notice, Skeleton } from "@fogon/ui";
import { Navigate } from "react-router";
import { OpenFolderButton } from "../../app/OpenFolder.tsx";
import { ErrorText, useProjects } from "../../app/projects.tsx";

/** `/chat`: the first project's chat, or the empty state that asks for a folder. */
export function ChatHome() {
  const projects = useProjects();
  if (projects.isError) {
    return (
      <main className="p-8">
        <Notice title="Fogón could not list the projects">
          <ErrorText error={projects.error} />
        </Notice>
      </main>
    );
  }
  if (!projects.isSuccess) {
    return (
      <main className="flex flex-col gap-3 p-8" aria-busy>
        <Skeleton className="h-16" />
      </main>
    );
  }
  const first = projects.data.projects[0];
  if (first !== undefined) {
    return <Navigate to={`/chat/${first.name}`} replace />;
  }
  return (
    <main className="p-8">
      <EmptyState
        title="No projects yet"
        description="Open a folder with your project's git clone. If it has a .fogon/ Fogón loads it; if not, Fogón creates it."
        action={<OpenFolderButton variant="primary">Open a folder…</OpenFolderButton>}
      />
    </main>
  );
}
