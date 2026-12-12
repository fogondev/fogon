import { buildPath, type components, type FogondClient, keys } from "@fogon/fogond-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useConnectionState, useFogond } from "../../app/connection.tsx";

export type Conversation = components["schemas"]["Conversation"];
export type ConversationMessage = components["schemas"]["ConversationMessage"];
export type Proposal = components["schemas"]["ConversationProposal"];

/** How often (ms) an open turn is looked at again: the daemon has no event for a conversation yet. */
const TURN_POLL_MS = 1500;

/** Lines the control plane writes as the agent when a turn did not end well; the thread shows them as failures. */
const FAILURE_PREFIXES = ["This turn did not finish", "This conversation spent its token budget"];

/** Whether an agent message is one of the control plane's failure lines. */
export function isFailureLine(message: ConversationMessage): boolean {
  return message.author === "agent" && FAILURE_PREFIXES.some((p) => message.text.startsWith(p));
}

/** Whether the conversation takes no more messages: closed (its agent deleted included) or its budget spent. */
export function isBlocked(conversation: Conversation): boolean {
  return (
    conversation.status === "closed" || conversation.spent_tokens >= conversation.budget_tokens
  );
}

/** Whether a turn is still to answer: the thread ends with the human's message. */
export function awaitingTurn(messages: readonly ConversationMessage[]): boolean {
  return messages.at(-1)?.author === "human";
}

/** `default` is what the daemon assumes when no workspace is named, so it is left out of the request. */
function ws(workspace: string): string | undefined {
  return workspace === "default" ? undefined : workspace;
}

function path(workspace: string, parts: string[]): string {
  return buildPath(["conversations", ...parts], { workspace: ws(workspace) });
}

/** The conversations of a project, most recently updated first. */
export function useConversations(workspace: string, project: string, enabled: boolean) {
  const client = useFogond();
  const connection = useConnectionState();
  return useQuery({
    queryKey: keys.conversations(workspace, project),
    queryFn: async () => {
      const doc = await client.get<{ conversations: Conversation[] }>(
        buildPath(["conversations"], { workspace: ws(workspace), project }),
      );
      return doc.conversations ?? [];
    },
    enabled: enabled && connection.kind === "connected" && !connection.setupMode,
  });
}

/** One conversation, looked at again while a turn runs. */
export function useConversation(workspace: string, id: string, poll: boolean) {
  const client = useFogond();
  return useQuery({
    queryKey: keys.conversation(id),
    queryFn: () => client.get<Conversation>(path(workspace, [id])),
    enabled: id !== "",
    refetchInterval: poll ? TURN_POLL_MS : false,
  });
}

/** The thread of a conversation, looked at again while a turn runs. */
export function useThread(workspace: string, id: string, poll: boolean) {
  const client = useFogond();
  return useQuery({
    queryKey: keys.conversationMessages(id),
    queryFn: async () => {
      const doc = await client.get<{ messages: ConversationMessage[] }>(
        buildPath(["conversations", id, "messages"], { workspace: ws(workspace), limit: 200 }),
      );
      return doc.messages ?? [];
    },
    enabled: id !== "",
    refetchInterval: poll ? TURN_POLL_MS : false,
  });
}

/** The ticket proposals of a conversation. */
export function useProposals(workspace: string, id: string, poll: boolean) {
  const client = useFogond();
  return useQuery({
    queryKey: keys.conversationProposals(id),
    queryFn: async () => {
      const doc = await client.get<{ proposals: Proposal[] }>(
        buildPath(["conversations", id, "proposals"], { workspace: ws(workspace) }),
      );
      return doc.proposals ?? [];
    },
    enabled: id !== "",
    refetchInterval: poll ? TURN_POLL_MS : false,
  });
}

/** Opens a conversation with `agent` about `project`. */
export async function openConversation(
  client: FogondClient,
  workspace: string,
  agent: string,
  project: string,
): Promise<Conversation> {
  return client.post<Conversation>(buildPath(["conversations"], { workspace: ws(workspace) }), {
    agent,
    project,
  });
}

/** Posts a human message, confirms or rejects a proposal: each refreshes what the thread shows. */
export function useConversationActions(workspace: string, id: string) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: keys.conversation(id) });
    void queryClient.invalidateQueries({ queryKey: keys.conversationMessages(id) });
    void queryClient.invalidateQueries({ queryKey: keys.conversationProposals(id) });
    void queryClient.invalidateQueries({ queryKey: keys.conversations() });
  };
  const post = useMutation({
    mutationFn: (text: string) =>
      client.post<ConversationMessage>(path(workspace, [id, "messages"]), { text }),
    onSuccess: refresh,
  });
  const decide = useMutation({
    mutationFn: ({ proposal, verb }: { proposal: string; verb: "confirm" | "reject" }) =>
      client.post<Proposal>(path(workspace, [id, "proposals", proposal, verb]), {}),
    onSuccess: () => {
      refresh();
      // A confirmation made tickets: the kitchen shows them.
      void queryClient.invalidateQueries({ queryKey: keys.kitchen() });
    },
  });
  return { post, decide };
}
