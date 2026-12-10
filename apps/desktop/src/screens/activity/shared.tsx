import { FogondError } from "@fogon/fogond-client";
import { Button, Notice } from "@fogon/ui";
import { useEffect, useState } from "react";
import { Link } from "react-router";

/** `value`, but only after it has stopped changing for `ms`; the same object while its JSON is unchanged. */
export function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  const json = JSON.stringify(value);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the JSON stands for the value
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(timer);
  }, [json, ms]);
  return settled;
}

function codeOf(error: unknown): string {
  return error instanceof FogondError ? error.code : "unknown";
}

/** What went wrong reading the runs, in the words of the contract's errors for the activity route. */
export function ActivityError({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const retry = (
    <Button size="sm" onClick={onRetry}>
      Try again
    </Button>
  );
  switch (codeOf(error)) {
    case "setup_required":
      return (
        <Notice
          tone="warning"
          title="Fogón is not set up yet"
          action={
            <Link
              to="/welcome"
              className="rounded-control text-body-sm font-medium text-ink-foreground underline underline-offset-4"
            >
              Go to setup
            </Link>
          }
        >
          Activity shows up once the kitchen is set up.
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
        <Notice title="Activity failed" action={retry}>
          Something went wrong talking to the daemon ({codeOf(error)}).
        </Notice>
      );
  }
}
