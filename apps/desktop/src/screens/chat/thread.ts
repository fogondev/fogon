import { formatDay } from "@fogon/ui";
import type { ChatMessage } from "./MessageView.tsx";

/** How far apart (ms) two messages of one author can be and still read as one run. */
const RUN_GAP = 5 * 60_000;

/** One row of the thread: a day's separator, or a message that may open a run of its author. */
export type ThreadRow =
  | { kind: "day"; key: string; label: string }
  | { kind: "message"; message: ChatMessage; first: boolean };

function epoch(at: string): number | null {
  const ms = Date.parse(at);
  return Number.isFinite(ms) ? ms : null;
}

/** The local calendar day of a moment, as a key. */
function dayOf(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

/** "Today", "Yesterday", or the date ("Dec 8", with the year when it is not this year's). */
export function dayLabel(ms: number, now: number = Date.now()): string {
  const day = dayOf(ms);
  if (day === dayOf(now)) {
    return "Today";
  }
  const yesterday = new Date(now);
  yesterday.setDate(yesterday.getDate() - 1);
  if (day === dayOf(yesterday.getTime())) {
    return "Yesterday";
  }
  return formatDay(ms, { now }) ?? "";
}

/** Who a run belongs to: the author and, for a note on an issue, the issue (its header names it). */
function speaker(message: ChatMessage): string {
  return `${message.author}|${message.source}|${message.issue?.key ?? ""}`;
}

/**
 * The thread's rows, in the order the API gives the messages (never re-sorted: a clock can disagree with the
 * order). A day separator goes before the first message of each day; a message opens a run when its author, its
 * issue or its day changes, or when it comes more than a few minutes after the one before.
 */
export function threadRows(
  messages: readonly ChatMessage[],
  now: number = Date.now(),
): ThreadRow[] {
  const rows: ThreadRow[] = [];
  let lastDay: string | null = null;
  let previous: { who: string; at: number | null } | null = null;
  for (const message of messages) {
    const at = epoch(message.at);
    const day: string | null = at === null ? lastDay : dayOf(at);
    const newDay = day !== null && day !== lastDay;
    if (newDay && at !== null) {
      rows.push({ kind: "day", key: `day:${message.id}`, label: dayLabel(at, now) });
    }
    const who = speaker(message);
    const apart =
      at !== null &&
      previous !== null &&
      previous.at !== null &&
      Math.abs(at - previous.at) > RUN_GAP;
    const first = newDay || previous === null || previous.who !== who || apart;
    rows.push({ kind: "message", message, first });
    lastDay = day;
    previous = { who, at };
  }
  return rows;
}
