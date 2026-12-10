import { buildPath, type components, isIssueKey, keys } from "@fogon/fogond-client";
import { Card, Chip, type ChipTone, Notice, PageTitle, SectionHeading, Skeleton } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { Approvals } from "./Approvals.tsx";
import { Decisions } from "./Decisions.tsx";
import { PassError } from "./errors.tsx";
import { SinceNotice } from "./since.tsx";

type Pass = components["schemas"]["Pass"];
type PullRequest = components["schemas"]["PullRequest"];

const CI_TONE: Record<PullRequest["ci"], ChipTone> = {
  passing: "success",
  failing: "failed",
  pending: "warning",
  none: "neutral",
};
const STATE_TONE: Record<PullRequest["state"], ChipTone> = {
  open: "running",
  merged: "success",
  closed: "neutral",
};
const VERDICT_TONE = { approved: "success", rejected: "failed", unknown: "warning" } as const;

const GITHUB_REASONS: Record<string, string> = {
  gh_missing: "The `gh` program is not installed, so Fogón cannot read pull requests.",
  gh_signed_out: "`gh` is signed out of GitHub (gh_signed_out). Sign in and try again.",
  github_failed: "A GitHub read failed just now. Try again in a moment.",
};

function PullRequestRow({ pr }: { pr: PullRequest }) {
  const review = pr.review_decision;
  return (
    <li>
      <Card className="flex flex-col gap-2">
        <p className="font-medium">
          <SafeText text={pr.title ?? "(no title)"} />
        </p>
        <div className="flex flex-wrap items-center gap-2 text-label">
          <span className="font-mono text-ink-muted">{`${pr.repo} #${pr.number}`}</span>
          <Chip tone={STATE_TONE[pr.state]}>{pr.state}</Chip>
          <Chip tone={CI_TONE[pr.ci]}>{`CI ${pr.ci}`}</Chip>
          {review === null ? null : (
            <Chip tone={review === "approved" ? "success" : "warning"}>{`Review ${review}`}</Chip>
          )}
          {pr.head_sha === null ? null : (
            <span className="font-mono text-ink-muted">{pr.head_sha.slice(0, 7)}</span>
          )}
          <SafeText text={`[Open on GitHub](${pr.url})`} />
        </div>
        {pr.since_checks ? <SinceNotice since={pr.since_checks} /> : null}
      </Card>
    </li>
  );
}

function Checks({ pass }: { pass: Pass }) {
  return (
    <section className="flex flex-col gap-2">
      <SectionHeading>What each station checked</SectionHeading>
      {pass.checks_truncated ? (
        <Notice tone="warning" title="Verdicts may be out of date">
          Multica cut the issue's comments, so a newer verdict may be missing.
        </Notice>
      ) : null}
      {pass.checks.length === 0 ? (
        <p className="text-body-sm text-ink-muted">No station has given a verdict yet.</p>
      ) : (
        <ul aria-label="What each station checked" className="flex flex-col gap-2">
          {pass.checks.map((check) => (
            <li key={check.gate} className="flex flex-wrap items-center gap-2 text-body-sm">
              <span className="font-mono">{check.gate}</span>
              <Chip tone={VERDICT_TONE[check.verdict]}>{check.verdict}</Chip>
              <span className="text-ink-muted">{`pass ${check.pass}`}</span>
              {check.head === null ? null : (
                <span className="font-mono text-ink-muted">{check.head.slice(0, 7)}</span>
              )}
              <span className="text-ink-muted">{`by ${check.station}`}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Body({ pass }: { pass: Pass }) {
  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-mono text-label text-ink-muted">{pass.issue.key}</span>
        <Chip>{pass.issue.status}</Chip>
        <span className="font-medium">
          <SafeText text={pass.issue.title ?? ""} />
        </span>
      </div>
      <Decisions pass={pass} />
      {pass.github === "unavailable" ? (
        <Notice tone="warning" title="GitHub is not available">
          {GITHUB_REASONS[pass.github_reason ?? ""] ?? "Pull requests cannot be read right now."}
        </Notice>
      ) : (
        <section className="flex flex-col gap-2">
          <SectionHeading>Pull requests</SectionHeading>
          {pass.prs.length === 0 ? (
            <p className="text-body-sm text-ink-muted">No pull request is linked yet.</p>
          ) : (
            <ul aria-label="Pull requests" className="flex flex-col gap-2">
              {pass.prs.map((pr) => (
                <PullRequestRow key={pr.url} pr={pr} />
              ))}
            </ul>
          )}
          {pass.prs_ignored > 0 ? (
            <p className="text-label text-ink-muted">
              {`${pass.prs_ignored} linked pull request${pass.prs_ignored === 1 ? " is" : "s are"} not shown (other provider, fork or outside the project).`}
            </p>
          ) : null}
        </section>
      )}
      <Checks pass={pass} />
    </div>
  );
}

/** The pass: one issue's delivery. Checks, pull requests, and the human's decisions (D91: after QA's gate). */
export function Pass() {
  const { key = "" } = useParams();
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode && isIssueKey(key);
  const query = useQuery({
    queryKey: keys.pass(key),
    queryFn: () => client.get<Pass>(buildPath(["issues", key, "pass"])),
    enabled: ready,
  });

  let body: React.ReactNode;
  if (query.isError) {
    body = <PassError error={query.error} onRetry={() => void query.refetch()} />;
  } else if (query.data === undefined) {
    body = (
      <div className="flex flex-col gap-3" aria-busy>
        <Skeleton className="h-10" />
        <Skeleton className="h-24" />
      </div>
    );
  } else {
    body = (
      <>
        <Body pass={query.data} />
        <Approvals issue={key} ready={ready} />
      </>
    );
  }
  return (
    <main className="flex flex-col gap-4 p-8">
      <PageTitle>The pass</PageTitle>
      {body}
    </main>
  );
}
