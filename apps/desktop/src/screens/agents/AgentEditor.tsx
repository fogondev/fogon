import { FogondError } from "@fogon/fogond-client";
import {
  Button,
  Dialog,
  DialogContent,
  DialogFooter,
  FieldError,
  FieldHint,
  Input,
  Notice,
  SegmentedControl,
  Sheet,
  SidePanel,
  Textarea,
} from "@fogon/ui";
import { useMutation } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { useFogond } from "../../app/connection.tsx";
import { ErrorText, isForbidden } from "../../app/projects.tsx";
import { AgentMemory } from "./AgentMemory.tsx";
import {
  type Agent,
  type AgentMcpServer,
  type AgentUpdate,
  agentsPath,
  egressList,
  isEgressHost,
  isSandboxImage,
  useRefreshAgents,
} from "./data.ts";
import { McpServers } from "./McpServers.tsx";
import { useMemoryProposals } from "./memory.ts";

/** The reasoning efforts an agent can ask for; "Default" leaves it to the provider. */
const EFFORTS = [
  { value: "default", label: "Default" },
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
] as const;

const FORM_ID = "agent-form";

const TALK = [
  { value: "off", label: "Off" },
  { value: "on", label: "On" },
] as const;

/** What the form holds: every field as text, so an empty field is what it says. */
interface Draft {
  instructions: string;
  skills: string;
  provider: string;
  model: string;
  effort: string;
  cap: string;
  talk: "on" | "off";
  image: string;
  egress: string;
  mcp: AgentMcpServer[];
}

function draftOf(agent: Agent): Draft {
  return {
    instructions: agent.instructions,
    skills: agent.skills.join(", "),
    provider: agent.profile.provider,
    model: agent.profile.model ?? "",
    effort: agent.profile.effort ?? "default",
    cap: agent.max_parallel_runs === null ? "" : String(agent.max_parallel_runs),
    talk: agent.talk.enabled ? "on" : "off",
    image: agent.sandbox.image ?? "",
    egress: agent.egress.allow.join(", "),
    mcp: agent.mcp_servers,
  };
}

/** The skills as the list the daemon stores: split on commas, trimmed, no empty names, no repeats. */
function skillList(text: string): string[] {
  return [...new Set(text.split(",").map((skill) => skill.trim()))].filter((skill) => skill !== "");
}

/** The cap as the daemon takes it: a whole number from 1, or `null` for no cap; `undefined` when it is not one. */
function capOf(text: string): number | null | undefined {
  const trimmed = text.trim();
  if (trimmed === "") {
    return null;
  }
  const value = Number(trimmed);
  return Number.isInteger(value) && value >= 1 ? value : undefined;
}

function updateOf(draft: Draft, unchanged: Agent): AgentUpdate | null {
  const cap = capOf(draft.cap);
  const image = draft.image.trim();
  const hosts = egressList(draft.egress);
  if (
    cap === undefined ||
    draft.provider.trim() === "" ||
    (image !== "" && !isSandboxImage(image)) ||
    !hosts.every(isEgressHost)
  ) {
    return null;
  }
  return {
    instructions: draft.instructions,
    skills: skillList(draft.skills),
    provider: draft.provider.trim(),
    model: draft.model.trim() === "" ? null : draft.model.trim(),
    effort: draft.effort === "default" ? null : draft.effort,
    max_parallel_runs: cap,
    talk: { enabled: draft.talk === "on" },
    sandbox: { image: image === "" ? null : image },
    // The servers go only when they changed: the daemon replaces the whole list with what it is given.
    ...(JSON.stringify(draft.mcp) === JSON.stringify(unchanged.mcp_servers)
      ? {}
      : { mcp_servers: draft.mcp }),
    // The added hosts go only when they changed: the daemon replaces the whole list with what it is given.
    ...(JSON.stringify(hosts) === JSON.stringify(egressList(unchanged.egress.allow.join(" ")))
      ? {}
      : { egress: { allow: hosts } }),
  };
}

/** The draft of one agent's fields and the write that saves them together. The template is never edited (S12). */
function useAgentDraft(agent: Agent, workspace: string) {
  const client = useFogond();
  const refresh = useRefreshAgents();
  const [draft, setDraft] = useState(() => draftOf(agent));
  const [saved, setSaved] = useState(false);
  const change = <K extends keyof Draft>(key: K, value: Draft[K]) => {
    setSaved(false);
    setDraft((old) => ({ ...old, [key]: value }));
  };
  const save = useMutation({
    mutationFn: (body: AgentUpdate) => client.post<Agent>(agentsPath(workspace, agent.name), body),
    onSuccess: async (updated) => {
      await refresh();
      setDraft(draftOf(updated));
      setSaved(true);
    },
  });
  const update = updateOf(draft, agent);
  const dirty = JSON.stringify(draft) !== JSON.stringify(draftOf(agent));
  const submit = () => {
    if (update !== null && dirty) {
      save.mutate(update);
    }
  };
  return { draft, change, save, saved: saved && !dirty, canSave: dirty && update !== null, submit };
}

type AgentDraft = ReturnType<typeof useAgentDraft>;

function AgentForm({ state }: { state: AgentDraft }) {
  const { draft, change, save } = state;
  const capInvalid = capOf(draft.cap) === undefined;
  const providerMissing = draft.provider.trim() === "";
  const image = draft.image.trim();
  const imageInvalid = image !== "" && !isSandboxImage(image);
  const badHosts = egressList(draft.egress).filter((host) => !isEgressHost(host));
  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    state.submit();
  };

  return (
    <form id={FORM_ID} onSubmit={onSubmit} className="@container flex flex-col gap-5">
      <div className="flex flex-col gap-1.5">
        <label htmlFor="agent-instructions" className="text-body-sm text-ink-muted">
          Instructions
        </label>
        <Textarea
          id="agent-instructions"
          size="default"
          rows={10}
          value={draft.instructions}
          onChange={(event) => change("instructions", event.target.value)}
          spellCheck={false}
        />
        <FieldHint>
          What the agent is told to be and to do, on top of the provider's prompt.
        </FieldHint>
      </div>
      <div className="flex flex-col gap-1.5">
        <label htmlFor="agent-skills" className="text-body-sm text-ink-muted">
          Skills
        </label>
        <Input
          id="agent-skills"
          value={draft.skills}
          placeholder="security, architecture"
          onChange={(event) => change("skills", event.target.value)}
          autoComplete="off"
          spellCheck={false}
        />
        <FieldHint>Separated by commas.</FieldHint>
      </div>
      <div className="grid grid-cols-1 gap-5 @md:grid-cols-2">
        <div className="flex flex-col gap-1.5">
          <label htmlFor="agent-provider" className="text-body-sm text-ink-muted">
            Provider
          </label>
          <Input
            id="agent-provider"
            value={draft.provider}
            onChange={(event) => change("provider", event.target.value)}
            aria-invalid={providerMissing}
            autoComplete="off"
            spellCheck={false}
          />
          {providerMissing ? <FieldError>The agent needs a provider.</FieldError> : null}
        </div>
        <div className="flex flex-col gap-1.5">
          <label htmlFor="agent-model" className="text-body-sm text-ink-muted">
            Model
          </label>
          <Input
            id="agent-model"
            value={draft.model}
            placeholder="Provider default"
            onChange={(event) => change("model", event.target.value)}
            autoComplete="off"
            spellCheck={false}
          />
        </div>
      </div>
      <div className="flex flex-col gap-1.5">
        <span className="text-body-sm text-ink-muted">Effort</span>
        <SegmentedControl
          label="Effort"
          value={draft.effort}
          onValueChange={(value) => change("effort", value)}
          options={EFFORTS}
        />
      </div>
      <div className="grid grid-cols-1 gap-5 @md:grid-cols-2">
        <div className="flex flex-col gap-1.5">
          <label htmlFor="agent-cap" className="text-body-sm text-ink-muted">
            Parallel runs
          </label>
          <Input
            id="agent-cap"
            type="number"
            min={1}
            inputMode="numeric"
            value={draft.cap}
            placeholder="No cap"
            onChange={(event) => change("cap", event.target.value)}
            aria-invalid={capInvalid}
            aria-describedby="agent-cap-help"
          />
          {capInvalid ? (
            <FieldError id="agent-cap-help">
              Use a whole number from 1, or leave it empty.
            </FieldError>
          ) : (
            <FieldHint id="agent-cap-help">The most runs of this agent at once.</FieldHint>
          )}
        </div>
        <div className="flex flex-col gap-1.5">
          <span className="text-body-sm text-ink-muted">Talk</span>
          <SegmentedControl
            label="Talk"
            value={draft.talk}
            onValueChange={(value) => change("talk", value)}
            options={TALK}
          />
        </div>
      </div>
      <div className="flex flex-col gap-1.5">
        <label htmlFor="agent-image" className="text-body-sm text-ink-muted">
          Sandbox image
        </label>
        <Input
          id="agent-image"
          value={draft.image}
          placeholder="The machine's image"
          onChange={(event) => change("image", event.target.value)}
          aria-invalid={imageInvalid}
          aria-describedby="agent-image-help"
          autoComplete="off"
          spellCheck={false}
        />
        {imageInvalid ? (
          <FieldError id="agent-image-help">
            Use one word with no spaces, not starting with a dash, or leave it empty.
          </FieldError>
        ) : (
          <FieldHint id="agent-image-help">
            What its sandboxes start from. A new image applies the next time the sandbox is idle.
          </FieldHint>
        )}
      </div>
      <div className="flex flex-col gap-1.5">
        <label htmlFor="agent-egress" className="text-body-sm text-ink-muted">
          Allowed hosts
        </label>
        <Input
          id="agent-egress"
          value={draft.egress}
          placeholder="registry.example.com, *.cdn.example.org"
          onChange={(event) => change("egress", event.target.value)}
          aria-invalid={badHosts.length > 0}
          aria-describedby="agent-egress-help"
          autoComplete="off"
          spellCheck={false}
        />
        {badHosts.length > 0 ? (
          <FieldError id="agent-egress-help">
            {badHosts.join(", ")} {badHosts.length === 1 ? "is" : "are"} not a host name. Use a name
            or a *. wildcard, with no URL or port.
          </FieldError>
        ) : (
          <FieldHint id="agent-egress-help">
            Its sandbox reaches nothing else than the model API, the git host of the project, the
            registries of its stack, its http MCP servers and the hosts listed here. Separated by
            commas.
          </FieldHint>
        )}
      </div>
      <McpServers servers={draft.mcp} onChange={(servers) => change("mcp", servers)} />
      {save.isError ? (
        <Notice
          title={
            isForbidden(save.error)
              ? "You are not allowed to edit this agent"
              : "Fogón could not save the agent"
          }
        >
          <ErrorText error={save.error} />
        </Notice>
      ) : null}
    </form>
  );
}

/** What deleting an agent does, in the words of the confirm dialog. */
function consequences(agent: Agent): string {
  const count = agent.projects.length;
  const where =
    count === 0
      ? "It is not assigned to any project."
      : `It is taken off ${count === 1 ? "1 project" : `${count} projects`} (${agent.projects.join(", ")}).`;
  return `${where} Tickets assigned to it lose their agent; its runs stay in Activity. This cannot be undone.`;
}

/** "Delete agent": a confirm dialog that says what happens to the assignments and the tickets. */
function DeleteAgentDialog({
  agent,
  workspace,
  onClose,
  onDeleted,
}: {
  agent: Agent;
  workspace: string;
  onClose: () => void;
  onDeleted: () => void;
}) {
  const client = useFogond();
  const refresh = useRefreshAgents();
  const remove = useMutation({
    mutationFn: () => client.delete<undefined>(agentsPath(workspace, agent.name)),
    onSuccess: async () => {
      await refresh();
      onDeleted();
    },
  });
  const isDefault =
    remove.error instanceof FogondError &&
    remove.error.code === "conflict" &&
    agent.default_for.length > 0;
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent confirm title={`Delete ${agent.name}?`} description={consequences(agent)}>
        {remove.isError ? (
          <Notice
            title={
              isDefault
                ? `${agent.name} is a project's default`
                : "Fogón could not delete the agent"
            }
          >
            {isDefault ? (
              `Make another agent the default of ${agent.default_for.join(", ")} first, then delete it.`
            ) : (
              <ErrorText error={remove.error} />
            )}
          </Notice>
        ) : null}
        <DialogFooter>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="destructive" disabled={remove.isPending} onClick={() => remove.mutate()}>
            Delete agent
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/**
 * One agent's fields beside the list (`panel`, on a wide window) or over it (`sheet`, on a narrow one). Its template
 * is named in the description and never changes; the footer, always in view, saves and deletes.
 */
export function AgentEditor(props: {
  agent: Agent;
  workspace: string;
  presentation: "panel" | "sheet";
  onClose: () => void;
  onDeleted: () => void;
}) {
  // A fresh draft for each agent: picking another one in the list starts from its fields.
  return <AgentEditorFor key={props.agent.name} {...props} />;
}

function AgentEditorFor({
  agent,
  workspace,
  presentation,
  onClose,
  onDeleted,
}: {
  agent: Agent;
  workspace: string;
  presentation: "panel" | "sheet";
  onClose: () => void;
  onDeleted: () => void;
}) {
  const [deleting, setDeleting] = useState(false);
  const state = useAgentDraft(agent, workspace);
  const description =
    agent.template === null
      ? "Created without a template"
      : `Created from the ${agent.template} template`;
  const footer = (
    <div className="flex w-full items-center gap-3">
      <Button
        type="submit"
        form={FORM_ID}
        variant="primary"
        disabled={!state.canSave || state.save.isPending}
      >
        Save changes
      </Button>
      <span role="status" className="min-w-0 flex-1 truncate text-body-sm text-ink-muted">
        {state.saved ? "Saved." : ""}
      </span>
      <Button onClick={() => setDeleting(true)}>Delete agent</Button>
    </div>
  );
  // What waits for a person comes first; with nothing waiting the memory stays below the fields it does not change.
  const waiting = useMemoryProposals(workspace, agent.name).data?.length ?? 0;
  const body = (
    <div className="flex flex-col gap-8">
      <AgentForm state={state} />
      <div className={waiting > 0 ? "order-first" : undefined}>
        <AgentMemory workspace={workspace} agent={agent.name} />
      </div>
    </div>
  );
  const dialog = deleting ? (
    <DeleteAgentDialog
      agent={agent}
      workspace={workspace}
      onClose={() => setDeleting(false)}
      onDeleted={() => {
        setDeleting(false);
        onDeleted();
      }}
    />
  ) : null;
  if (presentation === "panel") {
    return (
      <>
        <SidePanel
          label={agent.name}
          title={agent.name}
          description={description}
          footer={footer}
          onClose={onClose}
        >
          {body}
        </SidePanel>
        {dialog}
      </>
    );
  }
  return (
    <>
      <Sheet
        open
        onOpenChange={(open) => {
          if (!open) {
            onClose();
          }
        }}
        title={agent.name}
        description={description}
        footer={footer}
        width="wide"
      >
        <section aria-label={agent.name}>{body}</section>
      </Sheet>
      {dialog}
    </>
  );
}
