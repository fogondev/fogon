import type { components } from "@fogon/fogond-client";
import { StatusBadge, stationStateLabel, stationStatus } from "@fogon/ui";
import type { FogondErrorWords } from "../../app/errors.tsx";

export type LineCard = components["schemas"]["LineCard"];
export type ActionLine = components["schemas"]["ActionLine"];
type StationState = LineCard["state"];

/** A station's state as a badge of the one status vocabulary, with its finer words ("Listening"). */
export function StationBadge({ state, size }: { state: StationState; size?: "sm" | "default" }) {
  return <StatusBadge status={stationStatus(state)} label={stationStateLabel(state)} size={size} />;
}

// What needs a look first: a cooking burner, then one waiting on the human, then trouble, then the quiet ones.
const ATTENTION = ["cooking", "waiting", "blocked", "failed", "idle", "done"] as const;

/** The stations in the order a look needs them; the daemon's order stays among stations in the same state. */
export function byAttention<T extends { state: StationState }>(cards: readonly T[]): T[] {
  const rank = (card: T) => ATTENTION.indexOf(stationStatus(card.state));
  return cards
    .map((card, index) => ({ card, index }))
    .sort((a, b) => rank(a.card) - rank(b.card) || a.index - b.index)
    .map(({ card }) => card);
}

/** "2 cooking · 1 waiting on you": what needs a look, at one glance. */
export function lineSummary(states: readonly StationState[]): string {
  const cooking = states.filter((state) => stationStatus(state) === "cooking").length;
  const waiting = states.filter((state) => stationStatus(state) === "waiting").length;
  const parts = [
    ...(cooking > 0 ? [`${cooking} cooking`] : []),
    ...(waiting > 0 ? [`${waiting} waiting on you`] : []),
  ];
  return parts.length === 0 ? "Nothing cooking" : parts.join(" · ");
}

/** Where an issue opens: its detail beside the service board. */
export function issueHref(key: string): string {
  return `/service?${new URLSearchParams({ issue: key })}`;
}

/** What the line says when a read fails (`app/errors.tsx` has the shared words). */
export const LINE_ERRORS: FogondErrorWords = {
  what: "The line",
  setup: "The line shows up",
  codes: {
    not_found: {
      title: "Fogón does not know this station",
      body: "Check the agent name, or go back to the line.",
    },
  },
};
