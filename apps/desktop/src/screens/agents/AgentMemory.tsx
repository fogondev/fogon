import { FogondError } from "@fogon/fogond-client";
import {
  Button,
  Card,
  EmptyState,
  List,
  ListRow,
  ListSkeleton,
  Notice,
  Section,
  Timestamp,
} from "@fogon/ui";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";
import { ErrorText } from "../../app/projects.tsx";
import { type MemoryProposal, useDecideProposal, useMemoryProposals } from "./memory.ts";

const MEMORY_ERRORS: FogondErrorWords = {
  what: "The memory proposals",
  setup: "Memory proposals show up",
  failed: "The memory proposals failed to load",
};

/** A remote orchestrator keeps the agents' memory on its own machine: the daemon says `501 not_supported`. */
function isNotSupported(error: unknown): boolean {
  return error instanceof FogondError && error.code === "not_supported";
}

/** One proposal with the ticket whose run wrote it and the two decisions. The text is the agent's: shown as text. */
function ProposalRow({
  proposal,
  busy,
  onDecide,
}: {
  proposal: MemoryProposal;
  busy: boolean;
  onDecide: (verb: "approve" | "reject") => void;
}) {
  return (
    <ListRow
      title={proposal.text}
      description={
        <>
          {proposal.ticket === null ? "A run" : proposal.ticket} ·{" "}
          <Timestamp at={proposal.created_at} />
        </>
      }
      body={
        <span className="flex items-center gap-2">
          <Button size="sm" disabled={busy} onClick={() => onDecide("approve")}>
            Approve
          </Button>
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => onDecide("reject")}>
            Reject
          </Button>
        </span>
      }
    />
  );
}

/**
 * What the agent proposed for its own memory (S10, D146): nothing reaches it until a person approves it here. A run
 * that read outside text never gets this far, so what shows is only what a trusted run wrote.
 */
export function AgentMemory({ workspace, agent }: { workspace: string; agent: string }) {
  const proposals = useMemoryProposals(workspace, agent);
  const decide = useDecideProposal(workspace, agent);
  const found = proposals.data;
  return (
    <Section title="Memory" count={found?.length}>
      {proposals.isError ? (
        isNotSupported(proposals.error) ? (
          <EmptyState
            variant="inline"
            title="Reviewed on the orchestrator's machine"
            description="This orchestrator's memory is on the orchestrator's own machine, so its proposals are approved there."
          />
        ) : (
          <FogondErrorNotice
            error={proposals.error}
            onRetry={() => void proposals.refetch()}
            words={MEMORY_ERRORS}
          />
        )
      ) : found === undefined ? (
        <ListSkeleton label="Loading memory proposals" rows={2} twoLine />
      ) : found.length === 0 ? (
        <EmptyState
          variant="inline"
          title="Nothing waiting for you"
          description="What this agent proposes for its memory shows up here."
        />
      ) : (
        <Card padding="list">
          <List label="Memory proposals">
            {found.map((proposal) => (
              <ProposalRow
                key={proposal.id}
                proposal={proposal}
                busy={decide.isPending}
                onDecide={(verb) => decide.mutate({ id: proposal.id, verb })}
              />
            ))}
          </List>
        </Card>
      )}
      {decide.isError ? (
        <Notice title="Fogón could not record the decision">
          <ErrorText error={decide.error} />
        </Notice>
      ) : null}
    </Section>
  );
}
