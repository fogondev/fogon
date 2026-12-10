import type { components } from "@fogon/fogond-client";
import { Link } from "react-router";
import { type AnswerHandler, CardView } from "./CardView.tsx";
import { SafeText } from "./SafeText.tsx";

export type ChatMessage = components["schemas"]["ChatMessage"];

const AUTHORS: Record<ChatMessage["author"], string> = {
  human: "You",
  chief_of_staff: "Chief of Staff",
  fogond: "Fogón",
  other: "Someone else",
};

const TONE: Record<ChatMessage["author"], string> = {
  human: "border-surface-border bg-surface-raised",
  chief_of_staff: "border-surface-border bg-surface-card",
  fogond: "border-dashed border-surface-border bg-surface-card",
  other: "border-dashed border-surface-border bg-surface-card",
};

/** One message of the thread. A message of `other` shows its text only: no card, no chips (AC29). */
export function MessageView({
  message,
  onAnswer,
  disabled,
}: {
  message: ChatMessage;
  onAnswer: (message: ChatMessage) => AnswerHandler;
  disabled: boolean;
}) {
  const at = new Date(message.at);
  return (
    <li
      data-author={message.author}
      className={`flex flex-col gap-1 rounded-card border p-3 ${TONE[message.author]} ${message.author === "human" ? "ml-12" : "mr-12"}`}
    >
      <p className="flex flex-wrap items-center gap-2 text-label text-ink-muted">
        <span className="font-medium text-ink-foreground">{AUTHORS[message.author]}</span>
        {message.source === "issue" && message.issue !== null ? (
          <Link
            to={`/pass/${message.issue.key}`}
            className="font-mono text-status-running underline"
          >
            note on {message.issue.key}
          </Link>
        ) : null}
        <time dateTime={message.at}>
          {Number.isNaN(at.getTime())
            ? ""
            : at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}
        </time>
      </p>
      {message.text === "" ? null : (
        <p>
          <SafeText text={message.text} />
        </p>
      )}
      {message.failure === null ? null : (
        <p className="text-body-sm text-status-failed">
          The turn failed: <SafeText text={message.failure} />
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
    </li>
  );
}
