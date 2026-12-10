import { FogondError } from "@fogon/fogond-client";
import { Button, Notice } from "@fogon/ui";
import { useNavigate } from "react-router";

/** The error `code` of a failed request. */
export function codeOf(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** What went wrong reading the pass, in the words of the contract's errors for that route. */
export function PassError({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const navigate = useNavigate();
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
            <Button size="sm" onClick={() => void navigate("/welcome")}>
              Go to setup
            </Button>
          }
        >
          The pass opens once the kitchen is set up.
        </Notice>
      );
    case "not_found":
      return (
        <Notice title="Fogón does not know this issue">
          Check the issue key, or the issue belongs to a project outside the kitchen.
        </Notice>
      );
    case "orchestrator_unavailable":
      return (
        <Notice title="Multica did not answer" action={retry}>
          Fogón could not reach Multica. Nothing was lost; try again in a moment.
        </Notice>
      );
    default:
      return (
        <Notice title="The pass failed to load" action={retry}>
          Something went wrong talking to the daemon. Try again; if it keeps failing, restart
          fogond.
        </Notice>
      );
  }
}

/** What went wrong with a decision. `409 conflict` and a missing route get their own words. */
export function ActionError({ error, what }: { error: unknown; what: string }) {
  switch (codeOf(error)) {
    case "conflict":
      return (
        <Notice tone="warning" title="This changed since you looked">
          The pass was refreshed. Check it and decide again.
        </Notice>
      );
    case "orchestrator_unavailable":
      return <Notice title="Multica did not answer">{what} did not go through; try again.</Notice>;
    default:
      return (
        <Notice title={`${what} failed`}>
          The daemon answered with {codeOf(error)}. Nothing was changed.
        </Notice>
      );
  }
}
