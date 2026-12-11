/**
 * The status vocabulary: the one closed set of states a station, a run or an issue shows, with one label and one
 * color each. Screens map their machine values (`in_progress`, `running`, `ready_for_human`…) to a key here and
 * draw it with the shared status components; they never invent a label or a color for a state.
 */

/** A state in the vocabulary. */
export type StatusKey = "idle" | "cooking" | "waiting" | "blocked" | "failed" | "done";

/** What a state looks like and means. */
export interface StatusMeaning {
  /** The label the human reads. */
  label: string;
  /** The color token (`--fogon-color-<tone>`) of its dot and label. */
  tone:
    | "ink-faint"
    | "status-running"
    | "status-waiting"
    | "status-warning"
    | "status-failed"
    | "status-completed";
  /** One line for the guide and tooltips. */
  description: string;
  /** Whether its dot moves (only cooking: Fogón animates what is cooking, nothing else). */
  live: boolean;
  /** Sort order: what needs the human first, idle last. */
  rank: number;
}

/** Every state, in the order the gallery and the guide show them. */
export const STATUS_KEYS: readonly StatusKey[] = [
  "idle",
  "cooking",
  "waiting",
  "blocked",
  "failed",
  "done",
];

/** The vocabulary. */
export const STATUSES: Readonly<Record<StatusKey, StatusMeaning>> = {
  idle: {
    label: "Idle",
    tone: "ink-faint",
    description: "Nothing on the burner.",
    live: false,
    rank: 5,
  },
  cooking: {
    label: "Cooking",
    tone: "status-running",
    description: "A station is working on it now.",
    live: true,
    rank: 3,
  },
  waiting: {
    label: "Waiting on you",
    tone: "status-waiting",
    description: "It needs an answer, an approval or a decision from you.",
    live: false,
    rank: 0,
  },
  blocked: {
    label: "Blocked",
    tone: "status-warning",
    description: "It cannot go on until something outside it changes.",
    live: false,
    rank: 1,
  },
  failed: {
    label: "Failed",
    tone: "status-failed",
    description: "It stopped with an error.",
    live: false,
    rank: 2,
  },
  done: {
    label: "Done",
    tone: "status-completed",
    description: "It finished.",
    live: false,
    rank: 4,
  },
};

/** The keys sorted by rank: what needs the human first, idle last. */
export function statusByRank(keys: readonly StatusKey[]): StatusKey[] {
  return [...keys].sort((a, b) => STATUSES[a].rank - STATUSES[b].rank);
}
