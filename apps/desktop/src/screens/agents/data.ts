import { buildPath, type components, type FogondClient, keys } from "@fogon/fogond-client";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { useWorkspaceScope } from "../../app/workspace-scope.ts";

export type Agent = components["schemas"]["Agent"];
export type AgentTemplate = components["schemas"]["AgentTemplate"];
export type AgentCreate = components["schemas"]["AgentCreate"];
export type AgentUpdate = components["schemas"]["AgentUpdate"];
export type AgentMcpServer = components["schemas"]["AgentMcpServer"];

/** `fogon` is always present: it is never declared, edited or removed. */
export const FOGON_SERVER = "fogon";

/** The name of an MCP server the daemon accepts: 1 to 32 characters of `a-z0-9-`, not starting or ending with `-`. */
export function isMcpServerName(value: string): boolean {
  return /^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$/.test(value) && value !== FOGON_SERVER;
}

/** Whether `value` is a URL the daemon takes for an `http` server: https, or http for localhost. */
export function isMcpUrl(value: string): boolean {
  if (/[\s@]/.test(value) || value.length > 512) {
    return false;
  }
  try {
    const url = new URL(value);
    if (url.hostname === "") {
      return false;
    }
    return (
      url.protocol === "https:" ||
      (url.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname))
    );
  } catch {
    return false;
  }
}

/** The words of a field: split on commas or spaces, trimmed, without empty entries or repeats. */
export function words(text: string, separator: RegExp = /[\s,]+/): string[] {
  return [...new Set(text.split(separator).map((word) => word.trim()))].filter(
    (word) => word !== "",
  );
}

/** A secret name as the daemon takes it: letters, digits and `_`, not starting with a digit, never `FOGON_*`. */
export function isSecretName(value: string): boolean {
  return /^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(value) && !value.toUpperCase().startsWith("FOGON_");
}

/** A tool name: named one by one, no wildcard. */
export function isToolName(value: string): boolean {
  return /^[A-Za-z0-9_-]{1,64}$/.test(value);
}

/** The template an agent starts from when none is picked (S12): it always ships. */
export const GENERIC_TEMPLATE = "generic";

/** `1 to 32 characters of a-z0-9-, starting with a letter`: the daemon's rule for an agent's name. */
const AGENT_NAME = /^[a-z][a-z0-9-]{0,31}$/;

/** Whether `value` is a name the daemon accepts for an agent. */
export function isAgentName(value: string): boolean {
  return AGENT_NAME.test(value);
}

/** The longest sandbox image the daemon takes. */
const MAX_SANDBOX_IMAGE = 256;

/** Whether `value` is an image the daemon accepts: one word, not starting with `-`, at most 256 characters. */
export function isSandboxImage(value: string): boolean {
  return (
    value !== "" &&
    value.length <= MAX_SANDBOX_IMAGE &&
    !value.startsWith("-") &&
    // biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are what the rule refuses
    !/[\s\u0000-\u001f\u007f]/u.test(value)
  );
}

/**
 * Whether `value` is a host the daemon takes as an egress addition: a name (`registry.example.com`) or a `*.` wildcard
 * with at least two labels after it. No URL, path, port or user; case is folded to lower by the daemon.
 */
export function isEgressHost(value: string): boolean {
  const host = value.toLowerCase();
  const name = host.startsWith("*.") ? host.slice(2) : host;
  const labels = name.split(".");
  if (name === "" || name.length > 253 || (host.startsWith("*.") && labels.length < 2)) {
    return false;
  }
  return labels.every((label) => /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(label));
}

/** The hosts of an egress field: split on commas or spaces, lowercased, without empty entries or repeats. */
export function egressList(text: string): string[] {
  return [...new Set(words(text).map((host) => host.toLowerCase()))].sort();
}

/** The path of the agents of `workspace`, or of one of them. */
export function agentsPath(workspace: string, name?: string): string {
  return buildPath(name === undefined ? ["agents"] : ["agents", name], { workspace });
}

/** The agents of one workspace (`listAgents`). */
export async function fetchAgents(client: FogondClient, workspace: string): Promise<Agent[]> {
  const doc = await client.get<{ agents: Agent[] }>(agentsPath(workspace));
  return doc.agents ?? [];
}

/** The agents of the workspace the human is in; nothing is asked before the workspaces are known. */
export function useAgents() {
  const client = useFogond();
  const connection = useConnectionState();
  const scope = useWorkspaceScope();
  const ready = connection.kind === "connected" && !connection.setupMode && scope.settled;
  return {
    workspace: scope.current,
    query: useQuery({
      queryKey: keys.agents(scope.current),
      queryFn: () => fetchAgents(client, scope.current),
      enabled: ready,
    }),
  };
}

/** The templates of the workspace (`listAgentTemplates`). */
export function useTemplates(workspace: string, enabled = true) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  return useQuery({
    queryKey: keys.agentTemplates(workspace),
    queryFn: async () => {
      const doc = await client.get<{ templates: AgentTemplate[] }>(
        buildPath(["agent-templates"], { workspace }),
      );
      return doc.templates ?? [];
    },
    enabled: ready && enabled,
  });
}

/** Refreshes every list of agents (and the projects, whose chats follow the default agent). */
export function useRefreshAgents(): () => Promise<void> {
  const queryClient = useQueryClient();
  return async () => {
    await queryClient.invalidateQueries({ queryKey: keys.agents() });
  };
}

/** "claude-code · opus": the provider and, when one is set, the model. */
export function modelLabel(agent: Agent): string {
  const { provider, model } = agent.profile;
  return model === null ? provider : `${provider} · ${model}`;
}

/** The projects an agent is assigned to as a short line: the first two names, then how many more. */
export function projectsLine(projects: readonly string[]): string | null {
  if (projects.length === 0) {
    return null;
  }
  const shown = projects.slice(0, 2).join(", ");
  return projects.length > 2 ? `${shown} +${projects.length - 2}` : shown;
}
