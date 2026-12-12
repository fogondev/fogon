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
  Select,
  Skeleton,
} from "@fogon/ui";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { useFogond } from "../../app/connection.tsx";
import { ErrorText, isForbidden } from "../../app/projects.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import {
  type Agent,
  type AgentCreate,
  agentsPath,
  GENERIC_TEMPLATE,
  isAgentName,
  useRefreshAgents,
  useTemplates,
} from "./data.ts";

/**
 * "New agent" (S12): the human picks a template (the generic one is picked already) and names the agent; everything
 * else is edited afterwards, in the agent's panel. An agent is never born empty.
 */
export function CreateAgentDialog({
  workspace,
  onClose,
  onCreated,
}: {
  workspace: string;
  onClose: () => void;
  onCreated: (agent: Agent) => void;
}) {
  const client = useFogond();
  const refresh = useRefreshAgents();
  const templates = useTemplates(workspace);
  const [name, setName] = useState("");
  const [picked, setPicked] = useState<string | null>(null);
  const found = templates.data ?? [];
  const template =
    picked ??
    (found.some((entry) => entry.name === GENERIC_TEMPLATE) ? GENERIC_TEMPLATE : found[0]?.name);
  const description = found.find((entry) => entry.name === template)?.description;
  const valid = isAgentName(name);
  const create = useMutation({
    mutationFn: (body: AgentCreate) => client.post<Agent>(agentsPath(workspace), body),
    onSuccess: async (agent) => {
      await refresh();
      onCreated(agent);
    },
  });
  const conflict = create.error instanceof FogondError && create.error.code === "conflict";

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent
        title="New agent"
        description="It starts from a template; you edit everything afterwards."
      >
        {templates.isPending ? (
          <Skeleton className="h-24" aria-busy />
        ) : templates.isError ? (
          <>
            <Notice title="Fogón could not read the templates">
              <ErrorText error={templates.error} />
            </Notice>
            <DialogFooter>
              <Button onClick={onClose}>Close</Button>
            </DialogFooter>
          </>
        ) : (
          <form
            className="flex flex-col gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              if (valid && template !== undefined) {
                create.mutate({ name, template });
              }
            }}
          >
            <div className="flex flex-col gap-1.5">
              <label htmlFor="agent-name" className="text-body-sm text-ink-muted">
                Name
              </label>
              <Input
                id="agent-name"
                value={name}
                onChange={(event) => setName(event.target.value)}
                autoComplete="off"
                spellCheck={false}
                aria-invalid={name !== "" && !valid}
                aria-describedby="agent-name-help"
              />
              {name !== "" && !valid ? (
                <FieldError id="agent-name-help">
                  Use lowercase letters, digits and dashes, starting with a letter (up to 32).
                </FieldError>
              ) : (
                <FieldHint id="agent-name-help">
                  {conflict
                    ? "That name is taken in this workspace: pick another."
                    : "Required: lowercase letters, digits and dashes."}
                </FieldHint>
              )}
            </div>
            <div className="flex flex-col gap-1.5">
              <label htmlFor="agent-template" className="text-body-sm text-ink-muted">
                Template
              </label>
              <Select
                id="agent-template"
                value={template}
                onValueChange={setPicked}
                options={found.map((entry) => ({ value: entry.name, label: entry.name }))}
              />
              {description === undefined ? null : (
                <p className="text-body-sm text-ink-muted">
                  <SafeText text={description} />
                </p>
              )}
            </div>
            {create.isError && !conflict ? (
              <Notice
                title={
                  isForbidden(create.error)
                    ? "You are not allowed to create agents"
                    : "Fogón could not create the agent"
                }
              >
                <ErrorText error={create.error} />
              </Notice>
            ) : null}
            <DialogFooter>
              <Button type="button" onClick={onClose}>
                Cancel
              </Button>
              <Button
                type="submit"
                variant="primary"
                disabled={!valid || template === undefined || create.isPending}
              >
                Create agent
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}
