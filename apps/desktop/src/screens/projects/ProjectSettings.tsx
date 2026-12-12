import { buildPath, keys } from "@fogon/fogond-client";
import {
  Breadcrumb,
  Button,
  Card,
  Chip,
  EmptyState,
  List,
  ListRow,
  ListSkeleton,
  Notice,
  Page,
  PageHeader,
  PerspectiveAvatar,
  Section,
} from "@fogon/ui";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { ErrorText, fetchProjects } from "../../app/projects.tsx";
import { type Agent, fetchAgents, modelLabel } from "../agents/data.ts";

const SETTINGS_ERRORS: FogondErrorWords = {
  what: "The project's agents",
  setup: "The project's agents show up",
  failed: "The project's agents failed to load",
};

/** "Assign", "Unassign" and "Make default" of one agent for one project: the three writes of D138. */
function useAssignment(project: string) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const done = () => queryClient.invalidateQueries({ queryKey: keys.agents() });
  const assign = useMutation({
    mutationFn: (agent: string) =>
      client.post<Agent>(buildPath(["projects", project, "agents"]), { agent }),
    onSuccess: done,
  });
  const unassign = useMutation({
    mutationFn: (agent: string) =>
      client.delete<undefined>(buildPath(["projects", project, "agents", agent])),
    onSuccess: done,
  });
  const makeDefault = useMutation({
    mutationFn: (agent: string) =>
      client.post<Agent>(buildPath(["projects", project, "default-agent"]), { agent }),
    onSuccess: done,
  });
  return { assign, unassign, makeDefault };
}

function AgentRow({
  agent,
  project,
  busy,
  onAssign,
  onUnassign,
  onDefault,
}: {
  agent: Agent;
  project: string;
  busy: boolean;
  onAssign: () => void;
  onUnassign: () => void;
  onDefault: () => void;
}) {
  const assigned = agent.projects.includes(project);
  const isDefault = agent.default_for.includes(project);
  return (
    <ListRow
      title={agent.name}
      description={
        agent.template === null ? modelLabel(agent) : `${agent.template} · ${modelLabel(agent)}`
      }
      leading={<PerspectiveAvatar perspective="agent" agent={agent.name} size="lg" />}
      trailing={
        <span className="flex items-center gap-2">
          {isDefault ? <Chip tone="neutral">Default</Chip> : null}
          {isDefault ? null : (
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              aria-label={`Make ${agent.name} the default`}
              onClick={onDefault}
            >
              Make default
            </Button>
          )}
          <Button
            size="sm"
            disabled={busy || isDefault}
            aria-label={`${assigned ? "Unassign" : "Assign"} ${agent.name}`}
            title={isDefault ? "Make another agent the default first" : undefined}
            onClick={assigned ? onUnassign : onAssign}
          >
            {assigned ? "Unassign" : "Assign"}
          </Button>
        </span>
      }
    />
  );
}

/**
 * A project's settings (S1): which of the workspace's agents work on it, and which one takes its new tickets. The
 * project's own workspace decides which agents are offered.
 */
export function ProjectSettings() {
  const name = useParams().project ?? "";
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const projects = useQuery({
    queryKey: keys.projects(),
    queryFn: () => fetchProjects(client),
    enabled: ready,
  });
  const project = projects.data?.projects.find((entry) => entry.name === name);
  const workspace = project?.workspace;
  const agents = useQuery({
    queryKey: keys.agents(workspace),
    queryFn: () => fetchAgents(client, workspace ?? "default"),
    enabled: ready && workspace !== undefined && project?.synced === true,
  });
  const { assign, unassign, makeDefault } = useAssignment(name);
  const busy = assign.isPending || unassign.isPending || makeDefault.isPending;
  const failed = assign.error ?? unassign.error ?? makeDefault.error;
  const list = agents.data ?? [];

  const header = (
    <PageHeader
      title={name}
      breadcrumb={
        <Breadcrumb
          renderLink={routerLink}
          items={[
            { label: "Chat", href: `/chat/${encodeURIComponent(name)}` },
            { label: "Settings" },
          ]}
        />
      }
    />
  );

  if (projects.isError || agents.isError) {
    return (
      <Page header={header} width="reading">
        <FogondErrorNotice
          error={projects.error ?? agents.error}
          onRetry={() => {
            void projects.refetch();
            void agents.refetch();
          }}
          words={SETTINGS_ERRORS}
        />
      </Page>
    );
  }

  return (
    <Page header={header} width="reading">
      <Section
        title="Agents"
        description="The agents that work on this project's tickets. The default takes the new ones."
      >
        {failed === null ? null : (
          <Notice title="Fogón could not change the project's agents">
            <ErrorText error={failed} />
          </Notice>
        )}
        {project !== undefined && !project.synced ? (
          <Card>
            <EmptyState
              variant="inline"
              title="Not synced yet"
              description="Sync the project to the orchestrator, then assign its agents here."
            />
          </Card>
        ) : agents.data === undefined ? (
          <div aria-busy="true">
            <ListSkeleton label="Loading the agents" rows={3} twoLine leading />
          </div>
        ) : list.length === 0 ? (
          <Card>
            <EmptyState
              variant="inline"
              title="No agents in this workspace"
              description="Create one from a template on the Agents screen, then assign it here."
              action={
                <Button asChild variant="secondary">
                  <Link to="/agents">Go to Agents</Link>
                </Button>
              }
            />
          </Card>
        ) : (
          <Card padding="list">
            <List label="Agents of the project">
              {list.map((agent) => (
                <AgentRow
                  key={agent.name}
                  agent={agent}
                  project={name}
                  busy={busy}
                  onAssign={() => assign.mutate(agent.name)}
                  onUnassign={() => unassign.mutate(agent.name)}
                  onDefault={() => makeDefault.mutate(agent.name)}
                />
              ))}
            </List>
          </Card>
        )}
      </Section>
    </Page>
  );
}
