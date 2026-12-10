import { buildPath, type components, FogondError, keys } from "@fogon/fogond-client";
import {
  Button,
  Card,
  Chip,
  type ChipTone,
  EmptyState,
  Notice,
  SectionHeading,
  Skeleton,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { useFogond } from "../../app/connection.tsx";
import { formatSeconds } from "./format.ts";

type ActivityRun = components["schemas"]["ActivityRun"];
type IssueRef = components["schemas"]["IssueRef"];

/** How many runs the detail asks for (the newest ones). */
const RUN_LIMIT = 50;

const RUN_LABEL: Record<ActivityRun["activity_status"], string> = {
  waiting_on_you: "Waiting on you",
  running: "Running",
  failed: "Failed",
  completed: "Completed",
};

const RUN_TONE: Record<ActivityRun["activity_status"], ChipTone> = {
  waiting_on_you: "warning",
  running: "running",
  failed: "failed",
  completed: "success",
};

function RunItem({ run }: { run: ActivityRun }) {
  const tokens = run.tokens.total;
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-surface-border py-2 last:border-b-0">
      <Chip tone={RUN_TONE[run.activity_status]}>{RUN_LABEL[run.activity_status]}</Chip>
      <span className="text-body-sm">{run.agent ?? "unmapped"}</span>
      <span className="text-label text-ink-muted">
        {run.started_at === null ? "not started" : new Date(run.started_at).toLocaleString()}
      </span>
      <span className="text-label text-ink-muted">
        {run.duration_seconds === null ? "—" : formatSeconds(run.duration_seconds)}
      </span>
      <span className="text-label text-ink-muted">
        {tokens === null ? "tokens unknown" : `${tokens.toLocaleString("en-US")} tokens`}
      </span>
    </li>
  );
}

/** The detail of one issue: who holds it now, its runs, and the way to its pass and its chat. */
export function IssueDetail({
  issueKey,
  issue,
  handler,
  onClose,
}: {
  issueKey: string;
  /** What the board knows of the issue (null when it is not on the board). */
  issue: IssueRef | null;
  /** The station that has it on a burner now. */
  handler: string | null;
  onClose: () => void;
}) {
  const client = useFogond();
  const runs = useQuery({
    queryKey: keys.activity({ issue: issueKey, limit: RUN_LIMIT }),
    queryFn: () =>
      client.get<{ runs: ActivityRun[]; next_cursor: string | null }>(
        buildPath(["activity"], { issue: issueKey, limit: RUN_LIMIT }),
      ),
  });
  const project = issue?.project ?? runs.data?.runs[0]?.issue.project ?? null;

  let body: React.ReactNode;
  if (runs.isError) {
    body = (
      <Notice
        title="The runs failed to load"
        action={
          <Button size="sm" onClick={() => void runs.refetch()}>
            Try again
          </Button>
        }
      >
        Something went wrong asking the daemon (
        {runs.error instanceof FogondError ? runs.error.code : "unknown"}).
      </Notice>
    );
  } else if (runs.isPending) {
    body = <Skeleton className="h-16" aria-busy />;
  } else if (runs.data.runs.length === 0) {
    body = <EmptyState title="No runs yet" description="No station has worked on this issue." />;
  } else {
    body = (
      <ol aria-label="Runs">
        {runs.data.runs.map((run) => (
          <RunItem key={run.id} run={run} />
        ))}
      </ol>
    );
  }

  return (
    <section aria-label={issueKey} className="flex flex-col gap-3">
      <Card className="flex flex-col gap-3">
        <div className="flex items-start justify-between gap-3">
          <div>
            <p className="font-mono text-label text-ink-muted">{issueKey}</p>
            <SectionHeading>{issue?.title ?? "Untitled issue"}</SectionHeading>
          </div>
          <Button size="sm" onClick={onClose}>
            Close
          </Button>
        </div>
        <div className="flex flex-wrap items-center gap-2 text-body-sm text-ink-muted">
          {issue === null ? null : <Chip>{issue.status}</Chip>}
          {handler === null ? (
            <span>No station has it now</span>
          ) : (
            <span>On the burner of {handler}</span>
          )}
        </div>
        <div className="flex flex-wrap gap-3 text-body-sm">
          <Link to={`/pass/${issueKey}`} className="text-status-running underline">
            Open the pass
          </Link>
          {project === null ? null : (
            <Link to={`/chat/${project}`} className="text-status-running underline">
              Ask in the chat
            </Link>
          )}
        </div>
      </Card>
      <Card>{body}</Card>
    </section>
  );
}
