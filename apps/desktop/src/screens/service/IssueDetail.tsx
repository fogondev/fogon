import { buildPath, type components, keys } from "@fogon/fogond-client";
import {
  Button,
  DataTable,
  type DataTableColumn,
  EmptyState,
  formatDuration,
  formatTokens,
  IssueLink,
  issueStatus,
  issueStatusLabel,
  KeyValue,
  type KeyValueItem,
  runStatus,
  Section,
  Sheet,
  SidePanel,
  StationAvatar,
  StatusBadge,
  stationName,
  Timestamp,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";

type ActivityRun = components["schemas"]["ActivityRun"];
type IssueRef = components["schemas"]["IssueRef"];

/** How many runs the detail asks for (the newest ones). */
const RUN_LIMIT = 50;

/** A station with its avatar, the way every table of the app names one. */
function Station({ slug }: { slug: string | null }) {
  return (
    <span className="inline-flex max-w-full min-w-0 items-center gap-2">
      <StationAvatar station={slug ?? "unmapped"} size="xs" />
      <span className="truncate">{stationName(slug)}</span>
    </span>
  );
}

// The detail is narrow (a 380–420 px panel): status, station, start and duration always show; the tokens from
// 48rem of table, which the full-width sheet of a narrow window reaches.
const RUN_COLUMNS: DataTableColumn<ActivityRun>[] = [
  {
    key: "status",
    header: "Status",
    cell: (run) => <StatusBadge status={runStatus(run.activity_status)} size="sm" />,
  },
  {
    key: "station",
    header: "Station",
    cell: (run) => <Station slug={run.agent} />,
    grow: true,
  },
  {
    key: "started",
    header: "Started",
    cell: (run) => (run.started_at === null ? null : <Timestamp at={run.started_at} />),
    align: "end",
  },
  {
    key: "duration",
    header: "Duration",
    cell: (run) => formatDuration(run.duration_seconds),
    align: "end",
  },
  {
    key: "tokens",
    header: "Tokens",
    cell: (run) => formatTokens(run.tokens.total),
    align: "end",
    priority: "low",
  },
];

/** What the detail says when its runs fail to load (`app/errors.tsx` has the shared words). */
const RUNS_ERRORS: FogondErrorWords = {
  what: "The runs",
  setup: "The runs show up",
  failed: "The runs failed to load",
};

/** Who holds the issue now, in one sentence. */
function holder(handler: string | null): string {
  return handler === null ? "No station has it now" : `On the burner of ${stationName(handler)}`;
}

/** The body of the detail: the ways out, the issue's facts and its runs. */
function IssueBody({ issueKey, issue }: { issueKey: string; issue: IssueRef | null }) {
  const client = useFogond();
  const runs = useQuery({
    queryKey: keys.activity({ issue: issueKey, limit: RUN_LIMIT }),
    queryFn: () =>
      client.get<{ runs: ActivityRun[]; next_cursor: string | null }>(
        buildPath(["activity"], { issue: issueKey, limit: RUN_LIMIT }),
      ),
  });
  const project = issue?.project ?? runs.data?.runs[0]?.issue.project ?? null;

  const facts: KeyValueItem[] = [];
  if (issue !== null) {
    facts.push({
      label: "Status",
      value: (
        <StatusBadge
          status={issueStatus(issue.status)}
          label={issueStatusLabel(issue.status)}
          size="sm"
        />
      ),
    });
  }
  if (project !== null) {
    facts.push({ label: "Project", value: project });
  }

  // The pass is where a human decides: offered only once the issue is there.
  const atPass = issue?.status === "ready_for_human";
  return (
    // The reading width even when the sheet takes a narrow window's whole width: four short columns of runs stay
    // close together instead of spreading across the window.
    <div className="flex max-w-(--fogon-page-max-reading) flex-col gap-6">
      {atPass || project !== null ? (
        <div className="flex flex-wrap gap-2">
          {atPass ? (
            <Button asChild size="sm">
              <Link to={`/pass/${issueKey}`}>Open the pass</Link>
            </Button>
          ) : null}
          {project === null ? null : (
            <Button asChild size="sm">
              <Link to={`/chat/${project}`}>Ask in the chat</Link>
            </Button>
          )}
        </div>
      ) : null}
      {facts.length === 0 ? null : <KeyValue items={facts} />}
      <Section title="Runs" count={runs.data?.runs.length}>
        {runs.isError ? (
          <FogondErrorNotice
            error={runs.error}
            onRetry={() => void runs.refetch()}
            words={RUNS_ERRORS}
          />
        ) : (
          <DataTable
            surface="card"
            label="Runs"
            columns={RUN_COLUMNS}
            rows={runs.data?.runs ?? []}
            rowKey={(run) => run.id}
            loading={runs.isPending}
            loadingRows={3}
            empty={
              <EmptyState title="No runs yet" description="No station has worked on this issue." />
            }
          />
        )}
      </Section>
    </div>
  );
}

/** Props of {@link IssueDetail}. */
export interface IssueDetailProps {
  issueKey: string;
  /** What the board knows of the issue (null when it is not on the board). */
  issue: IssueRef | null;
  /** The station that has it on a burner now. */
  handler: string | null;
  /**
   * `panel`: beside the board on a wide window; the board stays usable and Esc closes it. `sheet`: over the board
   * on a narrow window, holding the focus until it closes.
   */
  presentation: "panel" | "sheet";
  onClose: () => void;
}

/** The detail of one issue: who holds it now, its facts, its runs, and the way to its pass and its chat. */
export function IssueDetail({ issueKey, issue, handler, presentation, onClose }: IssueDetailProps) {
  const title = <IssueLink issueKey={issueKey} title={issue?.title ?? "Untitled issue"} wrap />;
  if (presentation === "panel") {
    return (
      <SidePanel label={issueKey} title={title} description={holder(handler)} onClose={onClose}>
        <IssueBody issueKey={issueKey} issue={issue} />
      </SidePanel>
    );
  }
  return (
    <Sheet
      open
      onOpenChange={(open) => {
        if (!open) {
          onClose();
        }
      }}
      title={title}
      description={holder(handler)}
    >
      <section aria-label={issueKey}>
        <IssueBody issueKey={issueKey} issue={issue} />
      </section>
    </Sheet>
  );
}
