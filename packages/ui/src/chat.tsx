import type { StatusKey } from "@fogon/ui-tokens/status";
import type { ButtonHTMLAttributes, HTMLAttributes, ReactNode } from "react";
import { formatTokens } from "./labels.ts";
import { cn } from "./lib/cn.ts";
import { HEIGHT } from "./lib/size.ts";
import { StatusBadge } from "./status.tsx";

export interface BubbleProps extends HTMLAttributes<HTMLDivElement> {}

/**
 * What the human said, in the chat's bubble: the bubble fill, Andrew's shape (16 16 4 16, the tail at the bottom
 * right, toward the person), the message size of the thread. Everyone else's messages stay plain text beside their
 * avatar, so the two read apart without loud color.
 */
export function Bubble({ className, ...props }: BubbleProps) {
  return (
    <div
      data-bubble
      className={cn(
        "flex min-w-0 flex-col gap-2 rounded-card rounded-br-sm bg-surface-bubble px-4 py-3 text-body-lg leading-relaxed text-ink-foreground",
        className,
      )}
      {...props}
    />
  );
}

const PILL =
  "inline-flex shrink-0 items-center justify-center rounded-full border whitespace-nowrap transition-colors duration-150 disabled:pointer-events-none disabled:border-surface-border disabled:bg-transparent disabled:text-ink-faint";

export interface AnswerOptionProps extends ButtonHTMLAttributes<HTMLButtonElement> {}

/**
 * One answer the agent offers, tinted with the fire (Andrew's option pill): Flame edge, Flame tint, the
 * highlight ink. It answers a question in a single click, so it is warmer than a quick reply and calmer than the
 * view's primary.
 */
export function AnswerOption({ className, type = "button", ...props }: AnswerOptionProps) {
  return (
    <button
      type={type}
      className={cn(
        PILL,
        HEIGHT.default,
        "border-fire-flame bg-fire-tint px-3.5 text-body font-semibold text-fire-highlight hover:bg-fire-flame/20",
        className,
      )}
      {...props}
    />
  );
}

export interface QuickReplyProps extends ButtonHTMLAttributes<HTMLButtonElement> {}

/** A reply ready to send, over the composer: a quiet outline pill that fills under the pointer. */
export function QuickReply({ className, type = "button", ...props }: QuickReplyProps) {
  return (
    <button
      type={type}
      className={cn(
        PILL,
        HEIGHT.sm,
        "border-line-control bg-transparent px-3 text-body-sm font-medium text-ink-muted hover:bg-surface-raised hover:text-ink-foreground",
        className,
      )}
      {...props}
    />
  );
}

/** Where a ticket proposal stands. */
export type ProposalState = "pending" | "confirmed" | "rejected";

const PROPOSAL_STATUS: Record<ProposalState, { status: StatusKey; label: string }> = {
  pending: { status: "waiting", label: "Waiting for you" },
  confirmed: { status: "done", label: "Confirmed" },
  rejected: { status: "idle", label: "Rejected" },
};

/** Props of {@link ProposalCard}. */
export interface ProposalCardProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /** The proposed ticket's title. */
  title: string;
  /** What to do and why; may be empty. */
  description?: string;
  /** How a person will know it is done. */
  criteria: readonly string[];
  state: ProposalState;
  /** More tickets of the same proposal (the Architect's children), drawn under the criteria. */
  more?: ReactNode;
  /** Confirm and Reject: shown while the proposal is pending. */
  actions?: ReactNode;
  /** What came of a decision: the link to the ticket it made, or a line about a rejection. */
  outcome?: ReactNode;
}

/**
 * A ticket the agent proposes inside the conversation: its title, its words and its acceptance criteria, with the
 * human's decision beside them. Nothing exists until the person confirms: while pending it shows `actions`, after
 * it shows `outcome` (the ticket's link). It is the agent's offer, so it sits in the thread's flow as a bordered card.
 */
export function ProposalCard({
  title,
  description,
  criteria,
  state,
  more,
  actions,
  outcome,
  className,
  ...props
}: ProposalCardProps) {
  const meaning = PROPOSAL_STATUS[state];
  return (
    <section
      data-proposal={state}
      aria-label={`Proposed ticket: ${title}`}
      className={cn(
        "flex min-w-0 max-w-prose flex-col gap-3 rounded-card border bg-surface-card p-4",
        state === "pending" ? "border-fire-flame" : "border-line",
        className,
      )}
      {...props}
    >
      <header className="flex min-w-0 flex-wrap items-start justify-between gap-x-3 gap-y-1">
        <h3 className="min-w-0 text-body-lg font-semibold text-ink-foreground wrap-anywhere">
          {title}
        </h3>
        <StatusBadge size="sm" status={meaning.status} label={meaning.label} />
      </header>
      {description === undefined || description === "" ? null : (
        <p className="text-body whitespace-pre-wrap text-ink-muted wrap-anywhere">{description}</p>
      )}
      <div className="flex flex-col gap-1">
        <p className="text-label font-medium text-ink-faint">Acceptance criteria</p>
        <ul className="flex list-disc flex-col gap-1 pl-5 text-body text-ink-foreground">
          {criteria.map((criterion) => (
            <li key={criterion} className="wrap-anywhere">
              {criterion}
            </li>
          ))}
        </ul>
      </div>
      {more}
      {state === "pending" && actions !== undefined ? (
        <div className="flex flex-wrap items-center gap-2">{actions}</div>
      ) : null}
      {state !== "pending" && outcome !== undefined ? (
        <p className="text-body-sm text-ink-muted">{outcome}</p>
      ) : null}
    </section>
  );
}

/** Props of {@link TokenBudget}. */
export interface TokenBudgetProps extends HTMLAttributes<HTMLDivElement> {
  /** The input plus output tokens spent. */
  spent: number;
  /** What may be spent over all the turns. */
  budget: number;
}

/**
 * What a conversation has spent of its token budget: a thin bar and "12.4k of 200k tokens". The bar turns to the
 * failure ink once the budget is spent (the conversation then takes no more messages).
 */
export function TokenBudget({ spent, budget, className, ...props }: TokenBudgetProps) {
  const ratio = budget > 0 ? Math.min(spent / budget, 1) : 1;
  const exhausted = spent >= budget;
  return (
    // biome-ignore lint/a11y/useSemanticElements: a native <meter> cannot take the bar's own shape and tokens.
    <div
      role="meter"
      aria-label="Token budget"
      aria-valuemin={0}
      aria-valuemax={budget}
      aria-valuenow={Math.min(spent, budget)}
      aria-valuetext={`${formatTokens(spent) ?? spent} of ${formatTokens(budget) ?? budget} tokens`}
      data-exhausted={exhausted}
      className={cn("flex min-w-0 items-center gap-2 text-label text-ink-muted", className)}
      {...props}
    >
      <span
        aria-hidden
        className="h-1 w-16 shrink-0 overflow-hidden rounded-full bg-surface-raised"
      >
        <span
          className={cn(
            "block h-full rounded-full",
            exhausted ? "bg-status-failed" : "bg-fire-flame",
          )}
          style={{ width: `${Math.round(ratio * 100)}%` }}
        />
      </span>
      <span className="truncate">
        {formatTokens(spent) ?? spent} of {formatTokens(budget) ?? budget} tokens
      </span>
    </div>
  );
}
