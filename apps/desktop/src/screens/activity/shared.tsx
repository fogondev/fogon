import { FogondError } from "@fogon/fogond-client";
import { Button, FieldError, Notice } from "@fogon/ui";
import { type ReactNode, useEffect, useId, useState } from "react";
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

/** A row of exclusive choices, shown as pressed buttons (the app has no native select). */
export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <fieldset className="m-0 flex min-w-0 flex-col gap-1 border-0 p-0">
      <legend className="mb-1 p-0 text-label text-ink-muted">{label}</legend>
      <div className="flex gap-1">
        {options.map((option) => (
          <Button
            key={option.value}
            size="sm"
            variant={option.value === value ? "secondary" : "ghost"}
            aria-pressed={option.value === value}
            onClick={() => onChange(option.value)}
          >
            {option.label}
          </Button>
        ))}
      </div>
    </fieldset>
  );
}

/** A labelled field: `children` receives the id to put on its control. */
export function Field({
  label,
  error,
  children,
}: {
  label: string;
  error?: string | null;
  children: (props: { id: string; "aria-invalid": boolean }) => ReactNode;
}) {
  const id = useId();
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className="text-label text-ink-muted">
        {label}
      </label>
      {children({ id, "aria-invalid": error !== null && error !== undefined })}
      {error === null || error === undefined ? null : <FieldError>{error}</FieldError>}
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
          title="Fogón is not set up yet"
          action={
            <Link to="/welcome" className="text-status-running underline">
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
