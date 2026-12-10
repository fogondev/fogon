import type { components } from "@fogon/fogond-client";
import {
  Card,
  CodeSnippet,
  EmptyState,
  githubProblem,
  InlineCode,
  Notice,
  OutsideLink,
  Section,
  StatusBadge,
} from "@fogon/ui";
import { GitMerge, GitPullRequest, GitPullRequestClosed } from "lucide-react";
import { openOutside } from "../../app/links.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { ciLabel, prStateLabel, pullRequests, reviewLabel } from "./labels.ts";
import { SinceWarning } from "./since.tsx";

type Pass = components["schemas"]["Pass"];
type PullRequest = components["schemas"]["PullRequest"];

/** A pull request's icon by its state, in quiet ink: the badges carry the color. */
function PullIcon({ state }: { state: string }) {
  const Icon =
    state === "merged" ? GitMerge : state === "closed" ? GitPullRequestClosed : GitPullRequest;
  return (
    <Icon aria-hidden size={16} strokeWidth={1.75} className="mt-0.5 shrink-0 text-ink-muted" />
  );
}

/**
 * One pull request: its title, where it lives and its head, then its state as badges and the way to GitHub; the
 * "changed after the checks" warning under it. The badges move under the title when the row is narrow.
 */
function PullRequestRow({ pr }: { pr: PullRequest }) {
  const ci = ciLabel(pr.ci);
  const review = reviewLabel(pr.review_decision);
  const state = prStateLabel(pr.state);
  return (
    <li className="flex min-w-0 gap-3 px-4 py-3">
      <PullIcon state={pr.state} />
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex min-w-0 flex-wrap items-start gap-x-4 gap-y-2">
          <div className="flex min-w-[min(100%,12rem)] flex-1 flex-col gap-0.5">
            <p className="text-body-sm font-medium text-ink-foreground">
              <SafeText text={pr.title ?? "Untitled pull request"} />
            </p>
            <p className="flex min-w-0 items-center gap-1.5 text-label text-ink-muted">
              <span className="truncate tabular-nums">{`${pr.repo} #${pr.number}`}</span>
              {pr.head_sha === null ? null : (
                <>
                  <span aria-hidden className="text-ink-faint">
                    ·
                  </span>
                  <span className="font-mono text-ink-muted" title={pr.head_sha}>
                    {pr.head_sha.slice(0, 7)}
                  </span>
                </>
              )}
            </p>
          </div>
          <div className="flex shrink-0 flex-wrap items-center gap-2">
            {state === null ? null : (
              <StatusBadge size="sm" status={state.status} label={state.label} />
            )}
            <StatusBadge size="sm" status={ci.status} label={ci.label} />
            {review === null ? null : (
              <StatusBadge size="sm" status={review.status} label={review.label} />
            )}
            <OutsideLink href={pr.url} onOpen={openOutside}>
              Open on GitHub
            </OutsideLink>
          </div>
        </div>
        {pr.since_checks ? <SinceWarning since={pr.since_checks} /> : null}
      </div>
    </li>
  );
}

/** Why GitHub cannot be read, and the fix: the command to run, ready to copy. */
function GithubUnavailable({ reason }: { reason: string | null }) {
  const problem = githubProblem(reason ?? "github_failed");
  return (
    <Notice tone="warning" title="GitHub is not available">
      <div className="flex flex-col gap-2">
        <p>
          {problem === null ? (
            "Pull requests cannot be read right now."
          ) : (
            <>
              {`${problem.title}. `}
              <InlineCode text={problem.fix} />
            </>
          )}
        </p>
        {problem?.command ? (
          <CodeSnippet code={problem.command} copyLabel="Copy the command" className="max-w-xs" />
        ) : null}
      </div>
    </Notice>
  );
}

/** The issue's pull requests as GitHub has them now, or why GitHub cannot be read. */
export function PullRequests({ pass }: { pass: Pass }) {
  const unavailable = pass.github === "unavailable";
  return (
    <Section title="Pull requests" count={unavailable ? undefined : pass.prs.length}>
      {unavailable ? (
        <GithubUnavailable reason={pass.github_reason} />
      ) : pass.prs.length === 0 ? (
        <Card padding="none">
          <EmptyState
            title="No pull request yet"
            description="The developer links one to the issue when the work is ready for review."
          />
        </Card>
      ) : (
        <Card padding="none">
          <ul aria-label="Pull requests" className="flex flex-col divide-y divide-surface-border">
            {pass.prs.map((pr) => (
              <PullRequestRow key={pr.url} pr={pr} />
            ))}
          </ul>
        </Card>
      )}
      {pass.prs_ignored > 0 ? (
        <p className="text-label text-ink-muted">
          {`${pullRequests(pass.prs_ignored)} linked to the issue ${pass.prs_ignored === 1 ? "is" : "are"} not shown: another provider, a fork or a repository outside the project.`}
        </p>
      ) : null}
    </Section>
  );
}
