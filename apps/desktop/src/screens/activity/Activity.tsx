import { buildPath, type components, isIssueKey, keys } from "@fogon/fogond-client";
import {
  Button,
  CellValue,
  DataTable,
  type DataTableColumn,
  type DateRange,
  DateRangePicker,
  EmptyState,
  FieldError,
  formatDuration,
  formatTokens,
  IssueLink,
  Page,
  PageHeader,
  runStatus,
  SearchInput,
  Section,
  SegmentedControl,
  Select,
  StatusBadge,
  Timestamp,
  Toolbar,
} from "@fogon/ui";
import { useInfiniteQuery } from "@tanstack/react-query";
import { useId, useState } from "react";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { useProjects } from "../../app/projects.tsx";
import { Problems } from "../service/Problems.tsx";
import { rangeToParams } from "./format.ts";
import { Stats } from "./Stats.tsx";
import { ACTIVITY_ERRORS, useDebounced } from "./shared.tsx";

type ActivityRun = components["schemas"]["ActivityRun"];
type RunsPage = { runs: ActivityRun[]; next_cursor: string | null };
type RunStatus = ActivityRun["activity_status"];
type StatusFilter = RunStatus | "all";

// The labels are the status vocabulary's, in the order a human looks for them: what is cooking, what waits on them.
const STATUS_OPTIONS: { value: StatusFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "running", label: "Cooking" },
  { value: "waiting_on_you", label: "Waiting on you" },
  { value: "failed", label: "Failed" },
  { value: "completed", label: "Done" },
];

const NO_DATES: DateRange = { since: null, until: null };

/** Where a run's issue opens: its detail on the service board. */
function issueHref(run: ActivityRun): string | undefined {
  return isIssueKey(run.issue.key)
    ? `/service?${new URLSearchParams({ issue: run.issue.key })}`
    : undefined;
}

const COLUMNS: DataTableColumn<ActivityRun>[] = [
  {
    key: "status",
    header: "Status",
    cell: (run) => <StatusBadge status={runStatus(run.activity_status)} size="sm" />,
    width: "w-32",
  },
  {
    key: "issue",
    header: "Issue",
    // Untrusted text renders as text: the key and the title are plain strings, never markup.
    cell: (run) => <IssueLink issueKey={run.issue.key} title={run.issue.title ?? undefined} />,
    grow: true,
  },
  {
    key: "started",
    header: "Started",
    cell: (run) => <Timestamp at={run.started_at ?? run.created_at} />,
    align: "end",
  },
  {
    key: "duration",
    header: "Duration",
    cell: (run) => <CellValue value={formatDuration(run.duration_seconds)} />,
    align: "end",
    priority: "low",
  },
  {
    key: "tokens",
    header: "Tokens",
    cell: (run) => <CellValue value={formatTokens(run.tokens.total)} />,
    align: "end",
    priority: "low",
  },
];

const ALL = "all";

/** The project filter: every project, or one (Activity is per project). */
function ProjectSelect({
  value,
  onChange,
}: {
  value: string | null;
  onChange: (project: string | null) => void;
}) {
  const projects = useProjects();
  const options = [
    { value: ALL, label: "All projects" },
    ...(projects.data?.projects ?? []).map((p) => ({ value: p.name, label: p.name })),
  ];
  return (
    <Select
      label="Project"
      size="sm"
      value={value ?? ALL}
      onValueChange={(next) => onChange(next === ALL ? null : next)}
      options={options}
      className="w-48"
    />
  );
}

/**
 * Activity: the runs, newest first, the stats of a period (runs, tokens and cost by provider and model) and the
 * open problems, of one project or of all of them.
 */
export function Activity() {
  const [project, setProject] = useState<string | null>(null);
  return (
    <Page
      header={
        <PageHeader
          title="Activity"
          actions={<ProjectSelect value={project} onChange={setProject} />}
        />
      }
    >
      <Problems project={project} />
      <Runs project={project} />
      <Stats project={project} />
    </Page>
  );
}

function Runs({ project }: { project: string | null }) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const [status, setStatus] = useState<StatusFilter>("all");
  const [issue, setIssue] = useState("");
  const [dates, setDates] = useState<DateRange>(NO_DATES);
  const issueErrorId = useId();

  const issueError = issue === "" || isIssueKey(issue) ? null : "An issue key looks like FOGO-12.";
  const range = rangeToParams(dates);
  const filtered = status !== "all" || issue !== "" || dates.since !== null || dates.until !== null;
  const clear = () => {
    setStatus("all");
    setIssue("");
    setDates(NO_DATES);
  };

  // Only valid values reach the daemon; the fields settle for a moment before it is asked.
  const filters = useDebounced(
    {
      status: status === "all" ? undefined : status,
      project: project ?? undefined,
      issue: issueError === null && issue !== "" ? issue : undefined,
      since: range.since,
      until: range.until,
    },
    300,
  );

  const query = useInfiniteQuery({
    queryKey: keys.activity(filters),
    queryFn: ({ pageParam }) =>
      client.get<RunsPage>(buildPath(["activity"], { ...filters, cursor: pageParam })),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
    enabled: ready,
  });
  const runs = query.data?.pages.flatMap((page) => page.runs) ?? [];

  return (
    <Section title="Runs">
      <div className="flex flex-col gap-1">
        <Toolbar
          label="Run filters"
          actions={
            filtered ? (
              <Button variant="ghost" size="sm" onClick={clear}>
                Clear filters
              </Button>
            ) : undefined
          }
        >
          <SegmentedControl
            label="Status"
            size="sm"
            value={status}
            onValueChange={setStatus}
            options={STATUS_OPTIONS}
          />
          <SearchInput
            label="Issue"
            size="sm"
            placeholder="Issue"
            fieldClassName="w-28"
            value={issue}
            onValueChange={setIssue}
            aria-invalid={issueError !== null}
            aria-describedby={issueError === null ? undefined : issueErrorId}
            clearLabel="Clear the issue"
          />
          <DateRangePicker label="Dates" size="sm" value={dates} onChange={setDates} />
        </Toolbar>
        {issueError === null ? null : <FieldError id={issueErrorId}>{issueError}</FieldError>}
      </div>
      {query.isError ? (
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={ACTIVITY_ERRORS}
        />
      ) : (
        <>
          <DataTable
            surface="card"
            label="Runs"
            columns={COLUMNS}
            rows={runs}
            rowKey={(run) => run.id}
            rowHighlightKey={(run) => run.activity_status}
            rowHref={issueHref}
            linkColumn="issue"
            renderLink={routerLink}
            loading={query.data === undefined}
            empty={
              filtered ? (
                <EmptyState
                  title="No runs match"
                  description="Nothing has run with these filters."
                  action={
                    <Button size="sm" onClick={clear}>
                      Clear filters
                    </Button>
                  }
                />
              ) : (
                <EmptyState
                  title="No runs yet"
                  description="When a station starts cooking, its runs show up here."
                />
              )
            }
          />
          {query.hasNextPage ? (
            <div className="flex justify-center">
              <Button
                size="sm"
                disabled={query.isFetchingNextPage}
                onClick={() => void query.fetchNextPage()}
              >
                {query.isFetchingNextPage ? "Loading…" : "Load more"}
              </Button>
            </div>
          ) : null}
        </>
      )}
    </Section>
  );
}
