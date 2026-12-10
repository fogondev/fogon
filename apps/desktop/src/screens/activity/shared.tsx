import { FogondError } from "@fogon/fogond-client";
import { Button, type LinkRenderProps, Notice } from "@fogon/ui";
import { type ReactNode, useEffect, useState } from "react";
import { Link } from "react-router";
import { MISSING } from "./format.ts";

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

/** Draws a shared component's link with the app's router. */
export function routerLink({ href, className, children, ...rest }: LinkRenderProps) {
  return (
    <Link to={href} className={className} {...rest}>
      {children}
    </Link>
  );
}

/** A table cell's value, or a faint dash when there is none (so "nothing" never reads as a zero). */
export function Value({ text }: { text: string | null }) {
  return text === null ? <span className="text-ink-faint">{MISSING}</span> : text;
}

/**
 * A table with its visible title above it. The title is the table's caption for assistive technology already
 * (`DataTable`'s `label`), so the visible one is hidden from it.
 */
export function TableBlock({
  title,
  className,
  children,
}: {
  title: string;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div className={className}>
      <p aria-hidden className="mb-1 text-label font-medium text-ink-muted">
        {title}
      </p>
      {children}
    </div>
  );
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
