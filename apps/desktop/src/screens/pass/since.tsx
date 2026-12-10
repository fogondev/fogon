import type { components } from "@fogon/fogond-client";
import { TriangleAlert } from "lucide-react";

type PullRequest = components["schemas"]["PullRequest"];
export type SinceChecks = NonNullable<PullRequest["since_checks"]>;

const shortHead = (since: SinceChecks) => since.head.slice(0, 7);

/** The warning of a PR that is not at the commit the gates approved, as one line. */
export function sinceLine(since: SinceChecks): string {
  switch (since.status) {
    case "ahead":
      return `Changed after the checks: the gates approved ${shortHead(since)}`;
    case "diverged":
      return `The history changed after the checks (the gates approved ${shortHead(since)})`;
    default:
      return `The gates approved ${shortHead(since)}, which is not this pull request's head`;
  }
}

/**
 * The same warning inside the pull request's row: a warning icon and the line; for `ahead`, the files that changed
 * since, so the human sees what the gates did not check before merging.
 */
export function SinceWarning({ since }: { since: SinceChecks }) {
  const ahead = since.status === "ahead";
  return (
    <div className="flex min-w-0 items-start gap-2 text-body-sm">
      <TriangleAlert
        aria-hidden
        size={16}
        strokeWidth={1.75}
        className="mt-0.5 shrink-0 text-status-warning"
      />
      <div className="min-w-0 flex-1">
        <p className="text-ink-foreground">
          {ahead
            ? `Changed after the checks: the gates approved ${shortHead(since)}; since then:`
            : sinceLine(since)}
        </p>
        {ahead ? (
          <ul aria-label="Files changed after the checks" className="mt-1 flex flex-col gap-0.5">
            {since.files.map((file) => (
              <li key={file} title={file} className="truncate font-mono text-label text-ink-muted">
                {file}
              </li>
            ))}
            {since.files_truncated ? <li className="text-label text-ink-faint">and more</li> : null}
          </ul>
        ) : null}
      </div>
    </div>
  );
}
