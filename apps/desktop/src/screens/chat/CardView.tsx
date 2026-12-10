import type { components } from "@fogon/fogond-client";
import {
  Button,
  Card,
  IssueLink,
  StationAvatar,
  StatusBadge,
  type StatusBadgeProps,
  stationName,
} from "@fogon/ui";
import {
  Check,
  CircleHelp,
  ConciergeBell,
  ListChecks,
  type LucideIcon,
  ShieldAlert,
} from "lucide-react";
import { Link } from "react-router";
import { SafeText } from "./SafeText.tsx";

export type ChatCard = components["schemas"]["Card"];
type Answer = components["schemas"]["ChatMessage"]["answer"];
type Option = components["schemas"]["CardOption"];
type ApprovalCard = Extract<ChatCard, { type: "approval" }>;

/** What a human answer of a card sends: the option id (or `start`/`change`) and the text shown in the thread. */
export type AnswerHandler = (choice: string, text: string) => void;

const REASONS: Record<string, string> = {
  command_not_allowed: "the command is not on the station's list",
  multica_subcommand_not_allowed: "the Multica command is not on the station's list",
  structural: "the command's shape is not allowed",
};

/** An approval's state in the status vocabulary, with its own word. */
const APPROVAL_STATUS: Record<
  ApprovalCard["status"],
  Pick<StatusBadgeProps, "status" | "label">
> = {
  open: { status: "waiting" },
  allowed: { status: "done", label: "Allowed" },
  dismissed: { status: "idle", label: "Dismissed" },
};

function PassLink({ issueKey, title }: { issueKey: string; title?: string }) {
  return (
    <IssueLink
      issueKey={issueKey}
      title={title}
      href={`/pass/${issueKey}`}
      renderLink={({ href, className, children }) => (
        <Link to={href} className={className}>
          {children}
        </Link>
      )}
    />
  );
}

/**
 * A card is the body of its message: one flat surface under the text, its kind said by a 16 px icon beside the
 * first line (no eyebrow label), its actions at the bottom.
 */
function Frame({
  icon: Icon,
  tone = "text-ink-muted",
  lead,
  children,
}: {
  icon: LucideIcon;
  /** The icon's color: ink, or a status color when the card is a state (an order up waits on the human). */
  tone?: string;
  /** The card's first line: the question, the plan's title, what happened. */
  lead: React.ReactNode;
  children?: React.ReactNode;
}) {
  return (
    <Card data-card padding="sm" className="flex min-w-0 flex-col gap-3">
      <div className="flex min-w-0 items-start gap-2">
        <Icon aria-hidden size={16} strokeWidth={1.75} className={`mt-0.5 shrink-0 ${tone}`} />
        <div className="min-w-0 flex-1">{lead}</div>
      </div>
      {children === undefined ? null : (
        <div className="flex min-w-0 flex-col gap-3 pl-6">{children}</div>
      )}
    </Card>
  );
}

function Answered({ children }: { children: React.ReactNode }) {
  return (
    <p className="flex items-start gap-1.5 text-body-sm text-ink-muted">
      <Check
        aria-hidden
        size={16}
        strokeWidth={1.75}
        className="mt-0.5 shrink-0 text-status-success"
      />
      <span className="min-w-0">Answered: {children}</span>
    </p>
  );
}

function Options({
  options,
  answer,
  freeText,
  onAnswer,
  disabled,
}: {
  options: readonly Option[];
  answer: Answer;
  freeText: boolean;
  onAnswer: AnswerHandler;
  disabled: boolean;
}) {
  if (answer !== null) {
    const chosen = options.find((o) => o.id === answer.choice);
    return (
      <Answered>
        <SafeText text={chosen?.label ?? answer.text ?? answer.choice ?? ""} />
      </Answered>
    );
  }
  // Short options sit on one wrapping row; options that explain themselves stack, each with its line.
  const detailed = options.some((option) => option.detail !== undefined);
  return (
    <div className="flex flex-col gap-2">
      {options.length > 0 ? (
        <ul className={detailed ? "flex flex-col items-start gap-2" : "flex flex-wrap gap-2"}>
          {options.map((option) => (
            <li key={option.id} className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
              <Button
                size="sm"
                disabled={disabled}
                onClick={() => onAnswer(option.id, option.label)}
              >
                {option.label}
              </Button>
              {option.detail === undefined ? null : (
                <span className="min-w-0 text-label text-ink-muted">
                  <SafeText text={option.detail} />
                </span>
              )}
            </li>
          ))}
        </ul>
      ) : null}
      {freeText ? (
        <p className="text-label text-ink-muted">Or answer in your own words below.</p>
      ) : null}
    </div>
  );
}

/** One card of the thread. `approval` and `order_up` are read-only; answered cards show the answer and no actions. */
export function CardView({
  card,
  answer,
  onAnswer,
  disabled,
}: {
  card: ChatCard;
  answer: Answer;
  onAnswer: AnswerHandler;
  disabled: boolean;
}) {
  switch (card.type) {
    case "question":
      return (
        <Frame
          icon={CircleHelp}
          lead={
            <p className="font-medium text-ink-foreground">
              <SafeText text={card.prompt} />
            </p>
          }
        >
          <Options
            options={card.options}
            answer={answer}
            freeText={card.free_text}
            onAnswer={onAnswer}
            disabled={disabled}
          />
        </Frame>
      );
    case "relayed_question":
      return (
        <Frame
          icon={CircleHelp}
          lead={
            <div className="flex min-w-0 flex-col gap-1">
              <p className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5 text-label text-ink-muted">
                <StationAvatar station={card.from_role} size="xs" />
                <span>{stationName(card.from_role)} asks on</span>
                <PassLink issueKey={card.issue} />
              </p>
              <p className="font-medium text-ink-foreground">
                <SafeText text={card.prompt} />
              </p>
            </div>
          }
        >
          <Options
            options={card.options}
            answer={answer}
            freeText={card.free_text}
            onAnswer={onAnswer}
            disabled={disabled}
          />
        </Frame>
      );
    case "plan":
      return (
        <Frame
          icon={ListChecks}
          lead={
            <p className="font-medium text-ink-foreground">
              <SafeText text={card.title} />
            </p>
          }
        >
          <ol className="flex list-decimal flex-col gap-1 pl-5 text-body marker:text-ink-faint marker:tabular-nums">
            {card.steps.map((step, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: the steps are a fixed ordered list
              <li key={index} className="pl-1">
                <SafeText text={step} />
              </li>
            ))}
          </ol>
          {card.issues.length > 0 ? (
            <p className="flex flex-wrap gap-x-3 gap-y-1 text-body-sm">
              {card.issues.map((key) => (
                <PassLink key={key} issueKey={key} />
              ))}
            </p>
          ) : null}
          {answer !== null ? (
            <Answered>
              {answer.choice === "start" ? "Start" : (answer.text ?? answer.choice)}
            </Answered>
          ) : (
            <div className="flex flex-wrap gap-2">
              <Button size="sm" disabled={disabled} onClick={() => onAnswer("start", "Start")}>
                Start
              </Button>
              <Button
                size="sm"
                variant="ghost"
                disabled={disabled}
                onClick={() => onAnswer("change", "Change the plan")}
              >
                Change the plan
              </Button>
            </div>
          )}
        </Frame>
      );
    case "order_up":
      return (
        <Frame
          icon={ConciergeBell}
          tone="text-status-waiting"
          lead={
            <p className="min-w-0 text-ink-foreground">
              <PassLink issueKey={card.issue.key} title={card.issue.title ?? undefined} /> is ready
              at the pass with {card.pr_count} pull request{card.pr_count === 1 ? "" : "s"}.
            </p>
          }
        />
      );
    case "approval": {
      const state = APPROVAL_STATUS[card.status] ?? { status: "idle", label: card.status };
      return (
        <Frame
          icon={ShieldAlert}
          tone="text-status-waiting"
          lead={
            <p className="text-ink-foreground">
              The {stationName(card.station)} station was refused
              {card.subject === null ? "" : ` ${card.subject}`}:{" "}
              {REASONS[card.reason] ?? card.reason.replace(/_/g, " ")}.
            </p>
          }
        >
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-label text-ink-muted">
            <StatusBadge size="sm" {...state} />
            {card.issue === null ? null : <PassLink issueKey={card.issue} />}
            <span className="tabular-nums">
              {card.count} {card.count === 1 ? "refusal" : "refusals"} today
            </span>
          </div>
        </Frame>
      );
    }
  }
}
