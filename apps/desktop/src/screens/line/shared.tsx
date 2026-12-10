import { type components, FogondError } from "@fogon/fogond-client";
import { Button, Notice } from "@fogon/ui";
import { Link } from "react-router";

export type LineCard = components["schemas"]["LineCard"];
export type ActionLine = components["schemas"]["ActionLine"];
type StationState = LineCard["state"];

const STATE_LABEL: Record<StationState, string> = {
  cooking: "Working",
  listening: "Listening",
  waiting_on_you: "Waiting on you",
  handed_off: "Handed off",
  idle: "Idle",
};

const ROLE_LABEL: Record<string, string> = {
  "chief-of-staff": "Chief of Staff",
  architect: "Architect",
  developer: "Developer",
  devops: "DevOps",
  ciso: "CISO",
  qa: "QA",
};

export const stateLabel = (state: StationState): string => STATE_LABEL[state] ?? state;
export const roleLabel = (role: string): string => ROLE_LABEL[role] ?? role;

/** The time of an action line, or an empty string when the daemon did not know it. */
export function timeOf(at: string | null): string {
  if (at === null) {
    return "";
  }
  const d = new Date(at);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleTimeString();
}

export function codeOf(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** What went wrong, in the words of the contract's errors for the line routes. */
export function ErrorNotice({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  const retry =
    onRetry === undefined ? undefined : (
      <Button size="sm" onClick={onRetry}>
        Try again
      </Button>
    );
  switch (codeOf(error)) {
    case "setup_required":
      return (
        <Notice
          title="Fogón is not set up yet"
          action={
            <Link to="/welcome" className="text-status-running underline">
              Go to setup
            </Link>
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
