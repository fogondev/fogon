import { FogondError } from "@fogon/fogond-client";
import { Button, Notice } from "@fogon/ui";
import { Link } from "react-router";

function codeOf(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** What went wrong reading the brigade, in the words of the contract's errors for its routes. */
export function BrigadeError({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const retry = (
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
          The brigade shows up once the kitchen is set up.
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
        <Notice title="The brigade has no such station">
          Check the agent name, or go back to the brigade.
        </Notice>
      );
    case "refused":
      return (
        <Notice tone="warning" title="This station cannot be shown">
          A role with two or more agents makes every station detail unavailable. Keep one agent per
          role in factory.yaml.
        </Notice>
      );
    default:
      return (
        <Notice title="The brigade failed" action={retry}>
          Something went wrong talking to the daemon ({codeOf(error)}).
        </Notice>
      );
  }
}
