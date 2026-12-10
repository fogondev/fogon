import type { components } from "@fogon/fogond-client";
import { IssueLink, StationAvatar, Timestamp } from "@fogon/ui";
import { CircleAlert } from "lucide-react";
import { Link } from "react-router";
import { AgentText } from "./AgentText.tsx";
import { type AnswerHandler, CardView } from "./CardView.tsx";
import { SafeText } from "./SafeText.tsx";

export type ChatMessage = components["schemas"]["ChatMessage"];

const AUTHORS: Record<ChatMessage["author"], string> = {
  human: "You",
  chief_of_staff: "Chief of Staff",
  fogond: "Fogón",
  other: "Someone else",
};

/**
 * The avatar of an author: the Chief of Staff in its role color, Fogón as the kitchen (the neutral gear), anyone
 * else by initials. The human has none: their messages are the filled ones on the right.
 */
const AVATARS: Record<Exclude<ChatMessage["author"], "human">, string> = {
  chief_of_staff: "chief-of-staff",
  fogond: "fogond",
  other: "someone-else",
};

/** The room above a run: wide between runs, narrower right under a day's line. */
const RUN_GAP = "mt-6 [[role=separator]+&]:mt-4";

/** Draws an issue reference with the app's router. */
const routerLink = ({
  href,
  className,
  children,
}: {
  href: string;
  className: string;
  children: React.ReactNode;
}) => (
  <Link to={href} className={className}>
    {children}
  </Link>
);

/** The time of a message that does not open its run: quiet, shown while the pointer is over the message. */
function HoverTime({ at }: { at: string }) {
  return (
    <Timestamp
      at={at}
      format="time"
      className="text-caption text-ink-faint opacity-0 transition-opacity group-focus-within/message:opacity-100 group-hover/message:opacity-100"
    />
  );
}

/** What a message says: its text, a failed turn, and its card. A message of `other` shows its text only (AC29). */
function Body({
  message,
  onAnswer,
  disabled,
}: {
  message: ChatMessage;
  onAnswer: (message: ChatMessage) => AnswerHandler;
  disabled: boolean;
}) {
  return (
    <>
      {message.text === "" ? null : <AgentText text={message.text} />}
      {message.failure === null ? null : (
        <p className="flex max-w-prose items-start gap-1.5 text-body-sm text-status-failed">
          <CircleAlert aria-hidden size={16} strokeWidth={1.75} className="mt-0.5 shrink-0" />
          <span className="min-w-0">
            The turn failed: <SafeText text={message.failure} />
          </span>
        </p>
      )}
      {message.author !== "other" && message.card !== null ? (
        <CardView
          card={message.card}
          answer={message.answer}
          onAnswer={onAnswer(message)}
          disabled={disabled}
        />
      ) : null}
    </>
  );
}

/**
 * One message of the thread. The first message of a run names its author once (avatar, name, the issue of a note,
 * the time); the rest of the run sits under it and shows its time on hover. The human's messages are filled and on
 * the right; everyone else's are plain text on the left, so the two read apart without loud bubbles.
 */
export function MessageView({
  message,
  first,
  onAnswer,
  disabled,
}: {
  message: ChatMessage;
  /** Whether it opens a run of its author (then it carries the header). */
  first: boolean;
  onAnswer: (message: ChatMessage) => AnswerHandler;
  disabled: boolean;
}) {
  const author = message.author;
  if (author === "human") {
    return (
      <li
        data-author={author}
        className={`group/message flex min-w-0 flex-col items-end ${first ? RUN_GAP : "mt-1"}`}
      >
        {first ? <span className="sr-only">{AUTHORS.human}</span> : null}
        <div className="flex max-w-[85%] min-w-0 items-end gap-2">
          <HoverTime at={message.at} />
          <div className="flex min-w-0 flex-col gap-2 rounded-card bg-surface-raised px-3 py-2">
            <Body message={message} onAnswer={onAnswer} disabled={disabled} />
          </div>
        </div>
      </li>
    );
  }
  const note = message.source === "issue" ? message.issue : null;
  return (
    <li
      data-author={author}
      className={`group/message grid min-w-0 grid-cols-[2rem_minmax(0,1fr)_auto] gap-x-3 ${first ? RUN_GAP : "mt-1"}`}
    >
      <div className="flex justify-center">
        {first ? <StationAvatar station={AVATARS[author]} size="lg" /> : null}
      </div>
      <div className="flex min-w-0 flex-col gap-2">
        {first ? (
          <p className="flex min-h-8 min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 text-body-sm">
            <span className="font-medium text-ink-foreground">{AUTHORS[author]}</span>
            {note === null ? null : (
              <span className="flex min-w-0 items-baseline gap-1 text-ink-muted">
                on
                <IssueLink
                  issueKey={note.key}
                  title={note.title}
                  href={`/pass/${note.key}`}
                  renderLink={routerLink}
                />
              </span>
            )}
            <Timestamp at={message.at} format="time" className="text-label text-ink-faint" />
          </p>
        ) : null}
        <Body message={message} onAnswer={onAnswer} disabled={disabled} />
      </div>
      <div className="pt-0.5">{first ? null : <HoverTime at={message.at} />}</div>
    </li>
  );
}

/** A day's line across the thread: a static, labelled separator between two list items (an `<hr>` cannot sit in a list). */
export function DaySeparator({ label }: { label: string }) {
  return (
    // biome-ignore lint/a11y/useSemanticElements: an <hr> is not allowed as a child of <ol>.
    <li
      // biome-ignore lint/a11y/noNoninteractiveElementToInteractiveRole: a separator without a value is static, not a control.
      role="separator"
      aria-label={label}
      className="mt-8 flex items-center gap-3 text-label text-ink-muted first:mt-0"
    >
      <span aria-hidden className="h-px flex-1 bg-surface-border" />
      <span className="font-medium">{label}</span>
      <span aria-hidden className="h-px flex-1 bg-surface-border" />
    </li>
  );
}
