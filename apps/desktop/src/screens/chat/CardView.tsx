import type { components } from "@fogon/fogond-client";
import { Button, Card } from "@fogon/ui";
import { Link } from "react-router";
import { SafeText } from "./SafeText.tsx";

export type ChatCard = components["schemas"]["Card"];
type Answer = components["schemas"]["ChatMessage"]["answer"];
type Option = components["schemas"]["CardOption"];

/** What a human answer of a card sends: the option id (or `start`/`change`) and the text shown in the thread. */
export type AnswerHandler = (choice: string, text: string) => void;

const REASONS: Record<string, string> = {
  command_not_allowed: "the command is not on the station's list",
  multica_subcommand_not_allowed: "the Multica command is not on the station's list",
  structural: "the command's shape is not allowed",
};

function PassLink({ issueKey }: { issueKey: string }) {
  return (
    <Link to={`/pass/${issueKey}`} className="font-mono text-status-running underline">
      {issueKey}
    </Link>
  );
}

function Frame({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <Card data-card className="mt-2 flex flex-col gap-2 bg-surface-raised">
      <p className="text-label text-ink-muted">{label}</p>
      {children}
    </Card>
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
      <p className="text-body-sm text-ink-muted">
        Answered: <SafeText text={chosen?.label ?? answer.text ?? answer.choice ?? ""} />
      </p>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      {options.length > 0 ? (
        <ul className="flex flex-col gap-2">
          {options.map((option) => (
            <li key={option.id} className="flex flex-col items-start gap-1">
              <Button
                size="sm"
                disabled={disabled}
                onClick={() => onAnswer(option.id, option.label)}
              >
                {option.label}
              </Button>
              {option.detail === undefined ? null : (
                <span className="text-label text-ink-muted">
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
        <Frame label="Question">
          <p>
            <SafeText text={card.prompt} />
          </p>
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
        <Frame label={`Question from ${card.from_role} on ${card.issue}`}>
          <p>
            <SafeText text={card.prompt} />
          </p>
          <p className="text-label">
            <PassLink issueKey={card.issue} />
          </p>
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
        <Frame label="Plan">
          <p className="font-medium">
            <SafeText text={card.title} />
          </p>
          <ol className="list-decimal pl-5">
            {card.steps.map((step, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: the steps are a fixed ordered list
              <li key={index}>
                <SafeText text={step} />
              </li>
            ))}
          </ol>
          {card.issues.length > 0 ? (
            <p className="flex flex-wrap gap-2 text-label">
              {card.issues.map((key) => (
                <PassLink key={key} issueKey={key} />
              ))}
            </p>
          ) : null}
          {answer !== null ? (
            <p className="text-body-sm text-ink-muted">
              Answered: {answer.choice === "start" ? "Start" : (answer.text ?? answer.choice)}
            </p>
          ) : (
            <div className="flex gap-2">
              <Button
                size="sm"
                variant="primary"
                disabled={disabled}
                onClick={() => onAnswer("start", "Start")}
              >
                Start
              </Button>
              <Button
                size="sm"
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
        <Frame label="Order up">
          <p>
            <PassLink issueKey={card.issue.key} /> is ready at the pass with {card.pr_count} pull
            request
            {card.pr_count === 1 ? "" : "s"}.
          </p>
        </Frame>
      );
    case "approval":
      return (
        <Frame label="Approval needed">
          <p>
            The {card.station} station was refused{card.subject === null ? "" : ` ${card.subject}`}:{" "}
            {REASONS[card.reason] ?? card.reason}.
          </p>
          <p className="text-label text-ink-muted">
            {card.issue === null ? null : <PassLink issueKey={card.issue} />} {card.count}{" "}
            {card.count === 1 ? "refusal" : "refusals"} today, {card.status}.
          </p>
        </Frame>
      );
  }
}
