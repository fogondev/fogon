import { type components, FogondError } from "@fogon/fogond-client";
import { Button, Notice, StatusBadge, stationStatus } from "@fogon/ui";
import { Link } from "react-router";

export type LineCard = components["schemas"]["LineCard"];
export type ActionLine = components["schemas"]["ActionLine"];
type StationState = LineCard["state"];

/**
 * The states that rest like Idle in the status vocabulary but say more: the chat is open, or the station handed
 * its work on. They keep Idle's color with their own word.
 */
const PRECISE: Partial<Record<StationState, string>> = {
  listening: "Listening",
  handed_off: "Handed off",
};

/** A station's state as a badge of the one status vocabulary. */
export function StationBadge({ state, size }: { state: StationState; size?: "sm" | "default" }) {
  return <StatusBadge status={stationStatus(state)} label={PRECISE[state]} size={size} />;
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

export function codeOf(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** What went wrong, in the words of the contract's errors for the line routes. */
export function ErrorNotice({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  const retry =
    onRetry === undefined ? undefined : (
      <Button size="sm" variant="secondary" onClick={onRetry}>
        Try again
      </Button>
    );
  switch (codeOf(error)) {
    case "setup_required":
      return (
        <Notice
          title="Fogón is not set up yet"
          action={
            <Button asChild size="sm" variant="secondary">
              <Link to="/welcome">Go to setup</Link>
            </Button>
          }
        >
          The line shows up once the kitchen is set up.
        </Notice>
      );
    case "orchestrator_unavailable":
      return (
        <Notice title="Multica did not answer" action={retry}>
          Fogón could not reach Multica. Nothing was lost; try again in a moment.
        </Notice>
      );
    case "not_found":
      return (
        <Notice title="Fogón does not know this station">
          Check the agent name, or go back to the line.
        </Notice>
      );
    default:
      return (
        <Notice title="The line failed" action={retry}>
          Something went wrong talking to the daemon ({codeOf(error)}).
        </Notice>
      );
  }
}
