import type { components } from "@fogon/fogond-client";
import { Notice } from "@fogon/ui";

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

/** The same warning on the PR card; for `ahead` it lists the files that changed since. */
export function SinceNotice({ since }: { since: SinceChecks }) {
  if (since.status !== "ahead") {
    return <Notice tone="warning" title={sinceLine(since)} />;
  }
  return (
    <Notice
      tone="warning"
      title={`Changed after the checks: the gates approved ${shortHead(since)}; since then:`}
    >
      <ul aria-label="Files changed after the checks" className="flex flex-col gap-0.5">
        {since.files.map((file) => (
          <li key={file} className="font-mono text-label">
            {file}
          </li>
        ))}
        {since.files_truncated ? <li className="text-ink-muted">and more</li> : null}
      </ul>
    </Notice>
  );
}
