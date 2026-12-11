import { PathText } from "@fogon/ui";
import { FilePen, FileText, Plug, Search, Terminal, Users } from "lucide-react";
import { Fragment, type ReactNode } from "react";

/** What kind of step an action line is, from its template's verb. */
export type ActionKind = "read" | "edit" | "run" | "search" | "helper" | "tool" | "other";

/** An action line split into its verb and what it acted on (a path or a command), when it names one. */
export interface ActionParts {
  kind: ActionKind;
  /** The verb ("Edited"), or the whole line when it names no object ("Searched the code"). */
  verb: string;
  object: string | null;
  objectKind: "path" | "command" | null;
}

// The daemon's templates (crates/fogon-core/src/line/domain/summarizer.rs): a verb, then a path, a program or a
// tool; "a file", "a command" and "a tool" stand in when it could not show one.
const WITH_OBJECT: ReadonlyArray<{
  verb: string;
  kind: ActionKind;
  objectKind: "path" | "command";
  none: string;
}> = [
  { verb: "Read", kind: "read", objectKind: "path", none: "a file" },
  { verb: "Edited", kind: "edit", objectKind: "path", none: "a file" },
  { verb: "Wrote", kind: "edit", objectKind: "path", none: "a file" },
  { verb: "Ran", kind: "run", objectKind: "command", none: "a command" },
  { verb: "Used", kind: "tool", objectKind: "command", none: "a tool" },
];

const WHOLE: Readonly<Record<string, ActionKind>> = {
  "Searched the code": "search",
  "Started a helper": "helper",
};

/** Splits an action line; a line it does not know stays whole, as `other`. */
export function actionParts(text: string): ActionParts {
  const whole = WHOLE[text];
  if (whole !== undefined) {
    return { kind: whole, verb: text, object: null, objectKind: null };
  }
  for (const template of WITH_OBJECT) {
    const prefix = `${template.verb} `;
    if (!text.startsWith(prefix)) {
      continue;
    }
    const object = text.slice(prefix.length);
    if (object.trim() === "") {
      break;
    }
    if (object === template.none) {
      return { kind: template.kind, verb: text, object: null, objectKind: null };
    }
    return { kind: template.kind, verb: template.verb, object, objectKind: template.objectKind };
  }
  return { kind: "other", verb: text, object: null, objectKind: null };
}

/** How many times each path was edited or written in these action lines. */
export function editCounts(texts: readonly string[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const text of texts) {
    const parts = actionParts(text);
    if (parts.kind === "edit" && parts.object !== null) {
      counts.set(parts.object, (counts.get(parts.object) ?? 0) + 1);
    }
  }
  return counts;
}

const ICONS: Partial<Record<ActionKind, typeof FileText>> = {
  read: FileText,
  edit: FilePen,
  run: Terminal,
  search: Search,
  helper: Users,
  tool: Plug,
};

/** The Lucide icon of an action's kind; null for a line it does not know (the timeline draws a dot). */
export function ActionIcon({ kind, size = 14 }: { kind: ActionKind; size?: number }) {
  const Icon = ICONS[kind];
  return Icon === undefined ? null : <Icon aria-hidden size={size} strokeWidth={1.75} />;
}

/** The object of an action: a path cut from the start, or a command cut at the end. */
function ActionObject({ parts }: { parts: ActionParts }): ReactNode {
  if (parts.object === null) {
    return null;
  }
  return parts.objectKind === "path" ? (
    <PathText path={parts.object} className="flex-1 text-label text-ink-foreground" />
  ) : (
    <code className="min-w-0 flex-1 truncate font-mono text-label text-ink-foreground">
      {parts.object}
    </code>
  );
}

/**
 * One action line on one row: the kind's icon, the verb, and the object in mono. Agent text is untrusted (D58):
 * it is drawn as plain text, never as markup or a link.
 */
export function ActionSummary({ text, failed = false }: { text: string; failed?: boolean }) {
  const parts = actionParts(text);
  return (
    <span className="flex h-5 min-w-0 items-center gap-2 text-body-sm">
      <span aria-hidden className="grid size-3.5 shrink-0 place-items-center text-ink-faint">
        <ActionIcon kind={parts.kind} />
      </span>
      <span
        className={
          parts.object === null
            ? `min-w-0 truncate ${failed ? "text-status-failed" : "text-ink-muted"}`
            : `shrink-0 ${failed ? "text-status-failed" : "text-ink-muted"}`
        }
      >
        {parts.verb}
      </span>
      <ActionObject parts={parts} />
    </span>
  );
}

/**
 * A path that may wrap at its folders: a break is offered after every `/`, so a long path in a narrow well wraps as
 * `site/src/components/` + `Pricing.astro`, never inside a name. Still plain text (D58).
 */
function PathBreaks({ text }: { text: string }) {
  const parts = text.split("/");
  return (
    <>
      {parts.map((part, at) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a segment is its position in the path.
        <Fragment key={at}>
          {part}
          {at < parts.length - 1 ? (
            <>
              /<wbr />
            </>
          ) : null}
        </Fragment>
      ))}
    </>
  );
}

/**
 * An action line as a terminal prints it (a card's tail, the Watching log): the verb, then its object in mono, on
 * one line inside the well. Agent text stays plain text (D58).
 */
export function TerminalAction({ text, failed = false }: { text: string; failed?: boolean }) {
  const parts = actionParts(text);
  return (
    <span className={failed ? "text-status-failed" : "text-ink-muted"}>
      {parts.verb}
      {parts.object === null ? null : (
        <>
          {" "}
          <code className="font-mono text-ink-foreground">
            <PathBreaks text={parts.object} />
          </code>
        </>
      )}
    </span>
  );
}
