import { buildPath, type components, keys } from "@fogon/fogond-client";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useConnectionState, useFogond } from "../../app/connection.tsx";

export type MemoryProposal = components["schemas"]["AgentMemoryProposal"];

/** The path of the proposals of an agent, or of one decision on one of them. */
export function proposalsPath(
  workspace: string,
  agent: string,
  decision?: { id: number; verb: "approve" | "reject" },
): string {
  const base = ["agents", agent, "memory", "proposals"];
  return buildPath(decision === undefined ? base : [...base, String(decision.id), decision.verb], {
    workspace,
  });
}

/** What the agent proposed for its memory and nobody decided yet (`listAgentMemoryProposals`). */
export function useMemoryProposals(workspace: string, agent: string) {
  const client = useFogond();
  const connection = useConnectionState();
  return useQuery({
    queryKey: keys.agentMemory(workspace, agent),
    queryFn: async () => {
      const doc = await client.get<{ proposals: MemoryProposal[] }>(
        proposalsPath(workspace, agent),
      );
      return doc.proposals ?? [];
    },
    enabled: connection.kind === "connected" && !connection.setupMode,
  });
}

/** Approves or rejects one proposal; the list is read again either way, so a decided one leaves it. */
export function useDecideProposal(workspace: string, agent: string) {
  const client = useFogond();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (decision: { id: number; verb: "approve" | "reject" }) =>
      client.post<undefined>(proposalsPath(workspace, agent, decision), {}),
    onSettled: async () => {
      await queryClient.invalidateQueries({ queryKey: keys.agentMemory(workspace, agent) });
    },
  });
}
