import { buildPath, type components, FogondError, keys } from "@fogon/fogond-client";
import {
  Button,
  Card,
  CodeSnippet,
  Dialog,
  DialogContent,
  DialogFooter,
  InlineCode,
  Notice,
  Section,
  StationAvatar,
  StatusBadge,
  stationName,
} from "@fogon/ui";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { TriangleAlert } from "lucide-react";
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

/** Why the guard refused, as a sentence; a reason Fogón does not know yet reads as the guard's refusal. */
const REASONS: Record<string, string> = {
  command_not_allowed: "Not on the station's list of commands",
  multica_subcommand_not_allowed: "A Multica command not on the station's list",
  structural: "The command's shape is not allowed",
};

/** The warnings the contract asks for before "Allow always", one line each inside the card's row. */
function WarningLines({ card }: { card: ApprovalCard }) {
  const lines: [string, string][] = [];
  if (card.runs_code) {
    lines.push([
      "This can run code.",
      card.runs_code_reason === "project_runner"
        ? "It runs the repository's build scripts."
        : "Unknown program, it may run code.",
    ]);
  }
  if (card.affects_workflow) {
    lines.push([
      "This can move issues.",
      "The station could move issues between gates or reset their review counters.",
    ]);
  }
  if (lines.length === 0) {
    return null;
  }
  return (
    <ul aria-label="Before you allow it" className="flex flex-col gap-1">
      {lines.map(([title, text]) => (
        <li key={title} className="flex items-start gap-2 text-body-sm text-ink-muted">
          <TriangleAlert
            aria-hidden
            size={16}
            strokeWidth={1.75}
            className="mt-0.5 shrink-0 text-status-warning"
          />
          <p>
            <span className="font-medium text-ink-foreground">{title}</span> {text}
          </p>
        </li>
      ))}
    </ul>
  );
}

/** The same warnings as notices, in the confirmation. */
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

  const station = stationName(card.station);
  const error = allow.error ?? deny.error ?? installed.error;
  const refusals = `${card.count} ${card.count === 1 ? "refusal" : "refusals"} today`;

  return (
    <li data-card className="flex min-w-0 gap-3 px-4 py-3">
      <StationAvatar station={card.role} size="sm" />
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex min-w-0 flex-wrap items-start gap-x-4 gap-y-2">
          <div className="flex min-w-[min(100%,12rem)] flex-1 flex-col gap-0.5">
            <p className="text-body-sm font-medium text-ink-foreground">
              {`${station} was refused `}
              {card.subject === null ? "a command" : <InlineCode text={`\`${card.subject}\``} />}
            </p>
            <p className="text-label text-ink-muted">
              {`${REASONS[card.reason] ?? "Refused by the station's guard"} · ${refusals}`}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {decision?.kind === "denied" ? (
              <StatusBadge size="sm" status="idle" label="Denied" />
            ) : decision?.kind === "allowed" ? (
              <StatusBadge size="sm" status="done" label="Allowed" />
            ) : (
              <>
                <Button size="sm" disabled={deny.isPending} onClick={() => deny.mutate()}>
                  Deny
                </Button>
                {card.allowable ? (
                  <Button size="sm" onClick={() => setConfirming(true)}>
                    Allow always
                  </Button>
                ) : null}
              </>
            )}
          </div>
        </div>
        {decision?.kind === "denied" ? (
          <p className="text-body-sm text-ink-muted">Nothing changes for the station.</p>
        ) : decision?.kind === "allowed" ? (
          <div className="flex flex-col gap-2">
            <p className="text-body-sm text-ink-muted">
              Allowed from the station's next run, once this command runs on the host:
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <CodeSnippet
                code={decision.result.reinstall_command}
                copyLabel="Copy the command"
                className="min-w-0 flex-1 basis-64"
              />
              {decision.installed ? (
                <StatusBadge size="sm" status="done" label="Installed" />
              ) : (
                <Button size="sm" disabled={installed.isPending} onClick={() => installed.mutate()}>
                  I ran it
                </Button>
              )}
            </div>
          </div>
        ) : card.allowable ? (
          <WarningLines card={card} />
        ) : null}
        {error === null ? null : <ActionError error={error} what="The decision" />}
      </div>
      <Dialog open={confirming} onOpenChange={setConfirming}>
        <DialogContent
          confirm
          title="Allow always?"
          description={`${station} will be allowed ${card.subject ?? "this"} from its next run. The running agent is not paused.`}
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
    </li>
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
      <Section title="Approvals">
        <Notice tone="warning" title={missing ? "Approvals are not available" : "Approvals failed"}>
          {missing
            ? "This daemon does not serve approvals yet."
            : "The approval cards could not be read; the rest of the pass is fine."}
        </Notice>
      </Section>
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
    <Section
      title="Approvals"
      count={shown.size}
      description="Commands a station's guard refused on this issue."
    >
      <Card padding="none">
        <ul aria-label="Approval cards" className="flex flex-col divide-y divide-surface-border">
          {[...shown.values()].map((card) => (
            <CardRow key={card.id} card={card} decision={decisions[card.id]} onDecide={decide} />
          ))}
        </ul>
      </Card>
    </Section>
  );
}
