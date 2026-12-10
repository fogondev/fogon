import { buildPath, type components, isIssueKey, isName, keys } from "@fogon/fogond-client";
import {
  Button,
  Chip,
  type ChipTone,
  EmptyState,
  Input,
  PageTitle,
  SectionHeading,
  Skeleton,
} from "@fogon/ui";
import { useInfiniteQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { dayToInstant, formatCount, formatDuration } from "./format.ts";
import { Stats } from "./Stats.tsx";
import { ActivityError, Field, Segmented, useDebounced } from "./shared.tsx";

type ActivityRun = components["schemas"]["ActivityRun"];
type Page = { runs: ActivityRun[]; next_cursor: string | null };
type RunStatus = ActivityRun["activity_status"];
type StatusFilter = RunStatus | "all";

const STATUS_LABEL: Record<RunStatus, string> = {
  running: "Running",
  waiting_on_you: "Waiting on you",
  completed: "Completed",
  failed: "Failed",
};

const STATUS_TONE: Record<RunStatus, ChipTone> = {
  running: "running",
  waiting_on_you: "warning",
  completed: "success",
  failed: "failed",
};

const STATUS_OPTIONS: { value: StatusFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "running", label: "Running" },
  { value: "waiting_on_you", label: "Waiting on you" },
  { value: "failed", label: "Failed" },
  { value: "completed", label: "Completed" },
];

/** Activity: the runs, newest first, with their filters, and the stats of a period. */
export function Activity() {
  return (
    <main className="flex flex-col gap-6 p-8">
      <PageTitle>Activity</PageTitle>
      <Runs />
      <Stats />
    </main>
  );
}

function Runs() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const [status, setStatus] = useState<StatusFilter>("all");
  const [station, setStation] = useState("");
  const [issue, setIssue] = useState("");
  const [since, setSince] = useState("");
  const [until, setUntil] = useState("");

  const stationError =
    station === "" || isName(station) ? null : "A station name looks like developer.";
  const issueError = issue === "" || isIssueKey(issue) ? null : "An issue key looks like FOGO-12.";
  const sinceAt = dayToInstant(since);
  const untilAt = dayToInstant(until);
  const rangeError =
    sinceAt !== null && untilAt !== null && untilAt <= sinceAt
      ? "Until must be after Since."
      : null;

  // Only valid values reach the daemon; the fields settle for a moment before it is asked.
  const filters = useDebounced(
    {
      status: status === "all" ? undefined : status,
      agent: stationError === null && station !== "" ? station : undefined,
      issue: issueError === null && issue !== "" ? issue : undefined,
      since: sinceAt ?? undefined,
      until: rangeError === null ? (untilAt ?? undefined) : undefined,
    },
    300,
  );

  const query = useInfiniteQuery({
    queryKey: keys.activity(filters),
    queryFn: ({ pageParam }) =>
      client.get<Page>(buildPath(["activity"], { ...filters, cursor: pageParam })),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
    enabled: ready,
  });
  const runs = query.data?.pages.flatMap((page) => page.runs) ?? [];

  return (
    <section aria-label="Runs section" className="flex flex-col gap-4">
      <SectionHeading>Runs</SectionHeading>
      <div className="flex flex-wrap items-start gap-4">
        <Segmented label="Status" value={status} options={STATUS_OPTIONS} onChange={setStatus} />
        <Field label="Station" error={stationError}>
          {(p) => <Input {...p} value={station} onChange={(e) => setStation(e.target.value)} />}
        </Field>
        <Field label="Issue" error={issueError}>
          {(p) => <Input {...p} value={issue} onChange={(e) => setIssue(e.target.value)} />}
        </Field>
        <Field label="Since">
          {(p) => (
            <Input {...p} type="date" value={since} onChange={(e) => setSince(e.target.value)} />
          )}
        </Field>
        <Field label="Until" error={rangeError}>
          {(p) => (
            <Input {...p} type="date" value={until} onChange={(e) => setUntil(e.target.value)} />
          )}
        </Field>
      </div>
      {query.isError ? (
        <ActivityError error={query.error} onRetry={() => void query.refetch()} />
      ) : query.data === undefined ? (
        <Skeleton className="h-32 w-full" />
      ) : runs.length === 0 ? (
        <EmptyState title="No runs match" description="Nothing has run with these filters yet." />
      ) : (
        <>
          <ul aria-label="Runs" className="flex flex-col divide-y divide-surface-border">
            {runs.map((run) => (
              <RunRow key={run.id} run={run} />
            ))}
          </ul>
          {query.hasNextPage ? (
            <div>
              <Button
                size="sm"
                disabled={query.isFetchingNextPage}
                onClick={() => void query.fetchNextPage()}
              >
                Load more
              </Button>
            </div>
          ) : null}
        </>
      )}
    </section>
  );
}

function RunRow({ run }: { run: ActivityRun }) {
  const when = new Date(run.created_at);
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1 py-2 text-body-sm">
      <Chip tone={STATUS_TONE[run.activity_status]}>{STATUS_LABEL[run.activity_status]}</Chip>
      <span className="font-medium text-ink-foreground">
        <SafeText text={run.description} />
      </span>
      <span className="min-w-0 flex-1 truncate text-ink-muted">
        {run.issue.title === null ? null : <SafeText text={run.issue.title} />}
      </span>
      <span className="text-ink-muted">{formatDuration(run.duration_seconds)}</span>
      <span className="text-ink-muted">{`${formatCount(run.tokens.total)} tokens`}</span>
      <time dateTime={run.created_at} className="text-label text-ink-faint">
        {Number.isNaN(when.getTime()) ? "" : when.toLocaleString()}
      </time>
    </li>
  );
}
