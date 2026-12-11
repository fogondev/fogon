import { Ember } from "@fogon/brand";
import { Button, EmptyState, InlineCode, Notice, Page, Skeleton } from "@fogon/ui";
import { Link, Navigate } from "react-router";
import { OpenFolderButton } from "../../app/OpenFolder.tsx";
import { ErrorText, useProjects } from "../../app/projects.tsx";

/** `/chat`: the only project's chat, the picker when there are several, or the empty state that asks for a folder. */
export function ChatHome() {
  const projects = useProjects();
  if (projects.isError) {
    return (
      <Page width="reading" align="center">
        <Notice title="Fogón could not list the projects">
          <ErrorText error={projects.error} />
        </Notice>
      </Page>
    );
  }
  if (!projects.isSuccess) {
    return (
      <Page width="reading" align="center" fill>
        <div aria-busy className="flex flex-1 flex-col items-center justify-center gap-3">
          <Skeleton className="size-16 rounded-full" />
          <Skeleton className="h-4 w-40" />
          <Skeleton className="h-4 w-64" />
        </div>
      </Page>
    );
  }
  const all = projects.data.projects;
  const [only] = all;
  if (all.length === 1 && only !== undefined) {
    return <Navigate to={`/chat/${only.name}`} replace />;
  }
  if (all.length > 1) {
    // A chat is always about one project: with several, the human picks it (D105).
    return (
      <Page width="reading" align="center" fill>
        <EmptyState
          variant="page"
          media={<Ember state="idle" perspective="agent" size={72} />}
          title="Which project is this chat about?"
          description="A chat talks to the project's agent and uses the project's memory."
          action={
            <ul aria-label="Choose a project" className="flex flex-wrap justify-center gap-2">
              {all.map((project) => (
                <li key={project.name}>
                  <Button asChild>
                    <Link to={`/chat/${project.name}`}>{project.name}</Link>
                  </Button>
                </li>
              ))}
            </ul>
          }
        />
      </Page>
    );
  }
  return (
    <Page width="reading" align="center" fill>
      <EmptyState
        variant="page"
        media={<Ember state="idle" perspective="agent" size={72} />}
        title="No projects yet"
        description={
          <InlineCode text="Open a folder with your project's git clone. Fogón loads its `.fogon/`, or creates it." />
        }
        action={<OpenFolderButton variant="primary">Open a folder…</OpenFolderButton>}
      />
    </Page>
  );
}
