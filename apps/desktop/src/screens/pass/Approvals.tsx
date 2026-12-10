import { buildPath, type components, FogondError, keys } from "@fogon/fogond-client";
import {
  Button,
  Card,
  Dialog,
  DialogContent,
  DialogFooter,
  Notice,
  SectionHeading,
} from "@fogon/ui";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { useFogond } from "../../app/connection.tsx";
import { ActionError } from "./errors.tsx";

type ApprovalCard = components["schemas"]["ApprovalCard"];
type Allowed = {
  card: ApprovalCard;
  rule: { command?: string; multica?: string };
  reinstall_command: string;
};
/** What the human decided about a card, kept here because the open list stops holding it. */
type Decision =
  | { kind: "allowed"; result: Allowed; installed: boolean }
  | { kind: "denied"; card: ApprovalCard };

const REASONS: Record<string, string> = {
  command_not_allowed: "the command is not on the station's list",
  multica_subcommand_not_allowed: "the Multica command is not on the station's list",
  structural: "the command's shape is not allowed",
};

/** The warnings the contract asks for before "Allow always". */
function Warnings({ card }: { card: ApprovalCard }) {
  return (
    <>
      {card.runs_code ? (
        <Notice tone="warning" title="This can run code">
          {card.runs_code_reason === "project_runner"
            ? "It runs the repository's build scripts."
            : "Unknown program, it may run code."}
        </Notice>
      ) : null}
      {card.affects_workflow ? (
        <Notice tone="warning" title="This can move issues">
          The station could move issues between gates or reset their review counters.
        </Notice>
      ) : null}
    </>
  );
}

function CardRow({
  card,
  decision,
  onDecide,
}: {
  card: ApprovalCard;
  decision: Decision | undefined;
  onDecide: (id: string, decision: Decision) => void;
}) {
  const client = useFogond();
  const queryClient = useQueryClient();
  const [confirming, setConfirming] = useState(false);
  const refresh = () => queryClient.invalidateQueries({ queryKey: keys.approvals() });
  const idempotency = useRef(crypto.randomUUID());
  const path = (action: string) => buildPath(["approvals", card.id, action]);

  const allow = useMutation({
    mutationFn: () =>
      client.post<Allowed>(
        path("allow"),
        { station: card.station },
        { idempotencyKey: idempotency.current },
      ),
    onSuccess: (result) => {
      onDecide(card.id, { kind: "allowed", result, installed: false });
      void refresh();
    },
    onSettled: () => setConfirming(false),
  });
  const deny = useMutation({
    mutationFn: () => client.post<ApprovalCard>(path("dismiss"), {}),
    onSuccess: (updated) => {
      onDecide(card.id, { kind: "denied", card: updated });
      void refresh();
    },
  });
  const installed = useMutation({
    mutationFn: () => client.post<ApprovalCard>(path("installed"), {}),
    onSuccess: () => {
      if (decision?.kind === "allowed") {
        onDecide(card.id, { ...decision, installed: true });
      }
      void refresh();
    },
  });

  const what = `${card.station} station was refused${card.subject === null ? "" : ` ${card.subject}`}`;
  const error = allow.error ?? deny.error ?? installed.error;

  return (
    <Card data-card className="flex flex-col gap-2">
      <p>{`The ${what}: ${REASONS[card.reason] ?? card.reason}.`}</p>
      <p className="text-label text-ink-muted">
        {`${card.count} ${card.count === 1 ? "refusal" : "refusals"} today.`}
      </p>
      {decision?.kind === "denied" ? (
        <p className="text-body-sm text-ink-muted">Denied. Nothing changes for the station.</p>
      ) : decision?.kind === "allowed" ? (
        <div className="flex flex-col gap-2">
          <p className="text-body-sm">
            Allowed from the station's next run, once this command runs on the host:
          </p>
          <code className="rounded-control bg-surface-card p-2 font-mono text-label">
            {decision.result.reinstall_command}
          </code>
          {decision.installed ? (
            <p className="text-body-sm text-ink-muted">Marked as installed.</p>
          ) : (
            <div>
              <Button size="sm" disabled={installed.isPending} onClick={() => installed.mutate()}>
                I ran it
              </Button>
            </div>
          )}
        </div>
      ) : (
        <div className="flex flex-col gap-2">
          {card.allowable ? <Warnings card={card} /> : null}
          <div className="flex gap-2">
            {card.allowable ? (
              <Button size="sm" onClick={() => setConfirming(true)}>
                Allow always
              </Button>
            ) : null}
            <Button size="sm" disabled={deny.isPending} onClick={() => deny.mutate()}>
              Deny
            </Button>
          </div>
        </div>
      )}
      {error === null ? null : <ActionError error={error} what="The decision" />}
      <Dialog open={confirming} onOpenChange={setConfirming}>
        <DialogContent
          confirm
          title="Allow always?"
          description={`The ${card.station} station will be allowed ${card.subject ?? "this"} from its next run. The running agent is not paused.`}
        >
          <div className="flex flex-col gap-2">
            <Warnings card={card} />
          </div>
          <DialogFooter>
            <Button autoFocus onClick={() => setConfirming(false)}>
              Cancel
            </Button>
            <Button variant="destructive" disabled={allow.isPending} onClick={() => allow.mutate()}>
              Allow always
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}

/** The open approval cards of one issue (D59): a guard refusal the human can allow for good or deny. */
export function Approvals({ issue, ready }: { issue: string; ready: boolean }) {
  const client = useFogond();
  const [decisions, setDecisions] = useState<Record<string, Decision>>({});
  const query = useQuery({
    queryKey: keys.approvals("open"),
    queryFn: () =>
      client.get<{ cards: ApprovalCard[] }>(buildPath(["approvals"], { status: "open" })),
    enabled: ready,
  });
  const decide = (id: string, decision: Decision) =>
    setDecisions((old) => ({ ...old, [id]: decision }));

  if (query.isError) {
    const missing = query.error instanceof FogondError && query.error.status === 404;
    return (
      <Notice tone="warning" title={missing ? "Approvals are not available" : "Approvals failed"}>
        {missing
          ? "This daemon does not serve approvals yet."
          : "The approval cards could not be read; the rest of the pass is fine."}
      </Notice>
    );
  }
  const open = (query.data?.cards ?? []).filter((c) => c.issue === issue);
  const shown = new Map<string, ApprovalCard>();
  for (const card of open) {
    shown.set(card.id, card);
  }
  for (const [id, d] of Object.entries(decisions)) {
    shown.set(id, d.kind === "allowed" ? d.result.card : d.card);
  }
  if (shown.size === 0) {
    return null;
  }
  return (
    <section aria-label="Approvals" className="flex flex-col gap-2">
      <SectionHeading>Approvals</SectionHeading>
      {[...shown.values()].map((card) => (
        <CardRow key={card.id} card={card} decision={decisions[card.id]} onDecide={decide} />
      ))}
    </section>
  );
}
