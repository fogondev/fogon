import {
  Button,
  CellValue,
  DataTable,
  type DataTableColumn,
  EmptyState,
  Page,
  PageHeader,
  PerspectiveAvatar,
  Section,
} from "@fogon/ui";
import { Plus } from "lucide-react";
import { useState } from "react";
import { useNavigate, useParams } from "react-router";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { useNarrowWindow } from "../../app/sidebar-layout.ts";
import { AgentEditor } from "./AgentEditor.tsx";
import { CreateAgentDialog } from "./CreateAgent.tsx";
import { type Agent, modelLabel, projectsLine, useAgents } from "./data.ts";

/** What the agents screen says when a read fails (`app/errors.tsx` has the shared words). */
const AGENTS_ERRORS: FogondErrorWords = {
  what: "The agents",
  setup: "Agents show up",
  failed: "The agents failed to load",
};

const COLUMNS: DataTableColumn<Agent>[] = [
  {
    key: "name",
    header: "Agent",
    grow: true,
    sortValue: (agent) => agent.name,
    cell: (agent) => (
      <span className="flex min-w-0 items-center gap-2.5">
        <PerspectiveAvatar perspective="agent" agent={agent.name} size="sm" />
        <span className="truncate font-medium text-ink-foreground">{agent.name}</span>
      </span>
    ),
  },
  {
    key: "template",
    header: "Template",
    priority: "medium",
    width: "w-36",
    cell: (agent) => <CellValue value={agent.template} />,
  },
  {
    key: "model",
    header: "Provider and model",
    priority: "medium",
    width: "w-56",
    cell: (agent) => <span className="truncate">{modelLabel(agent)}</span>,
  },
  {
    key: "projects",
    header: "Projects",
    priority: "low",
    width: "w-56",
    cell: (agent) => <CellValue value={projectsLine(agent.projects)} />,
  },
];

/**
 * The agents of the workspace (S1): the list, "New agent" from a template (S12) and one agent's fields beside the
 * list. The workspace is the one chosen in the sidebar.
 */
export function Agents() {
  const { workspace, query } = useAgents();
  const navigate = useNavigate();
  const narrow = useNarrowWindow();
  const selected = useParams().agent ?? null;
  const [creating, setCreating] = useState(false);
  const agents = query.data;
  const current = agents?.find((agent) => agent.name === selected) ?? null;

  const header = (
    <PageHeader
      title="Agents"
      description={
        workspace === "default" ? undefined : `The agents of the ${workspace} workspace.`
      }
      actions={
        <Button
          size="lg"
          variant={current === null ? "primary" : "secondary"}
          onClick={() => setCreating(true)}
        >
          <Plus size={16} strokeWidth={1.75} aria-hidden />
          New agent
        </Button>
      }
    />
  );
  const dialog = creating ? (
    <CreateAgentDialog
      workspace={workspace}
      onClose={() => setCreating(false)}
      onCreated={(agent) => {
        setCreating(false);
        void navigate(`/agents/${encodeURIComponent(agent.name)}`);
      }}
    />
  ) : null;

  if (query.isError) {
    return (
      <Page header={header}>
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={AGENTS_ERRORS}
        />
        {dialog}
      </Page>
    );
  }

  return (
    <div className="flex h-full min-h-0">
      <Page header={header}>
        <Section title="Agents" count={agents?.length}>
          <DataTable
            surface="card"
            label="Agents"
            columns={COLUMNS}
            rows={agents ?? []}
            rowKey={(agent) => agent.name}
            rowHref={(agent) => `/agents/${encodeURIComponent(agent.name)}`}
            renderLink={routerLink}
            selectedKey={selected ?? undefined}
            defaultSort={{ key: "name", direction: "ascending" }}
            loading={agents === undefined}
            empty={
              <EmptyState
                title="No agents yet"
                description="An agent takes the tickets of the projects it is assigned to. Start from a template and make it yours."
                action={
                  <Button variant="secondary" onClick={() => setCreating(true)}>
                    New agent
                  </Button>
                }
              />
            }
          />
        </Section>
      </Page>
      {current === null ? null : (
        <AgentEditor
          agent={current}
          workspace={workspace}
          presentation={narrow ? "sheet" : "panel"}
          onClose={() => void navigate("/agents")}
          onDeleted={() => void navigate("/agents")}
        />
      )}
      {dialog}
    </div>
  );
}
