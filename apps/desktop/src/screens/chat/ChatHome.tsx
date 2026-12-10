import { Ember } from "@fogon/brand";
import { EmptyState, Notice, Page, Skeleton } from "@fogon/ui";
import { Navigate } from "react-router";
import { OpenFolderButton } from "../../app/OpenFolder.tsx";
import { ErrorText, useProjects } from "../../app/projects.tsx";
import { FILL } from "./layout.ts";

/** `/chat`: the first project's chat, or the empty state that asks for a folder. */
export function ChatHome() {
  const projects = useProjects();
  if (projects.isError) {
    return (
      <Page width="reading">
        <Notice title="Fogón could not list the projects">
          <ErrorText error={projects.error} />
        </Notice>
      </Page>
    );
  }
  if (!projects.isSuccess) {
    return (
      <Page width="reading" className={FILL}>
        <div aria-busy className="flex flex-1 flex-col items-center justify-center gap-3">
          <Skeleton className="size-16 rounded-full" />
          <Skeleton className="h-4 w-40" />
          <Skeleton className="h-4 w-64" />
        </div>
      </Page>
    );
  }
  const first = projects.data.projects[0];
  if (first !== undefined) {
    return <Navigate to={`/chat/${first.name}`} replace />;
  }
  return (
    <Page width="reading" className={FILL}>
      <EmptyState
        variant="page"
        media={<Ember state="idle" station="chief-of-staff" size={72} />}
        title="No projects yet"
        description="Open a folder with your project's git clone. Fogón loads its .fogon/, or creates it."
        action={<OpenFolderButton variant="primary">Open a folder…</OpenFolderButton>}
      />
    </Page>
  );
}
