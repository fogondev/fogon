import { buildPath, type components, keys } from "@fogon/fogond-client";
import {
  Burner,
  Button,
  Card,
  EmptyState,
  formatDuration,
  formatTokens,
  issueStatus,
  issueStatusLabel,
  ListSkeleton,
  pullRequests,
  roleInk,
  runStatus,
  Section,
  Sheet,
  SidePanel,
  StatusBadge,
  stationCharacterState,
  stationName,
  stationStateLabel,
  stationStatus,
  TicketLog,
  type TicketLogEntry,
  TicketPaper,
  Timestamp,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { Link } from "react-router";
import { useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";

type ActivityRun = components["schemas"]["ActivityRun"];
type IssueRef = components["schemas"]["IssueRef"];
type StationState = components["schemas"]["StationState"];

/** How many runs the detail asks for (the newest ones). */
const RUN_LIMIT = 50;

/**
 * Where the issue stands on the service board, from what the board already holds: hanging on the rail (since it
 * was fired), on a station's burner (since it was lit), or up at the pass (its pull requests and how long it waits).
 */
export type IssuePlace =
  | { kind: "rail"; firedAt: string | null; repo: string | null }
  | { kind: "burner"; agent: string; role: string; state: StationState; since: number | null }
  | { kind: "pass"; prCount: number; waitingSeconds: number | null };

/** What the detail says when its runs fail to load (`app/errors.tsx` has the shared words). */
const RUNS_ERRORS: FogondErrorWords = {
  what: "The runs",
  setup: "The runs show up",
  failed: "The runs failed to load",
};

/** A run as a turn in the ticket's log: the station, how it went, when, how long and how many tokens. */
function turn(run: ActivityRun): TicketLogEntry {
  const tokens = formatTokens(run.tokens.total);
  const figures = [
    formatDuration(run.duration_seconds, { coarse: true }),
    tokens === null ? null : `${tokens} tokens`,
  ].filter((part): part is string => part !== null);
  return {
    id: run.id,
    station: run.role ?? run.agent ?? "unmapped",
    agent: run.agent ?? undefined,
    name: stationName(run.agent),
    status: runStatus(run.activity_status),
    ...(run.started_at === null ? {} : { at: <Timestamp at={run.started_at} /> }),
    ...(figures.length === 0 ? {} : { detail: figures.join(" · ") }),
  };
}

/** The paper's corner: how long the ticket has been where it stands. */
function age(place: IssuePlace | null) {
  if (place === null) {
    return undefined;
  }
  if (place.kind === "rail") {
    return place.firedAt === null ? undefined : (
      <>
        fired <Timestamp at={place.firedAt} />
      </>
    );
  }
  if (place.kind === "burner") {
    return place.since === null ? undefined : (
      <>
        lit <Timestamp at={place.since} />
      </>
    );
  }
  return place.waitingSeconds === null
    ? undefined
    : `waiting ${formatDuration(place.waitingSeconds, { coarse: true })}`;
}

/** Where it stands, in a sentence: the human reads the place before the history. */
function Where({ place }: { place: IssuePlace }) {
  if (place.kind === "burner") {
    const state = stationCharacterState(place.state);
    return (
      <Section title="On the burner">
        <Card variant="panel" className="flex min-w-0 items-center gap-4">
          {/* The ticket's station standing on its stove, as on the board. */}
          <Burner station={place.role} agent={place.agent} state={state} />
          <div className="flex min-w-0 flex-1 flex-col items-start gap-1.5">
            <span
              className={`max-w-full truncate text-body-lg font-semibold ${roleInk(place.role, place.agent)}`}
            >
              {stationName(place.agent)}
            </span>
            <StatusBadge
              status={stationStatus(place.state)}
              label={stationStateLabel(place.state)}
              size="sm"
            />
          </div>
        </Card>
      </Section>
    );
  }
  if (place.kind === "rail") {
    return (
      <Section title="On the rail">
        <p className="text-body text-ink-muted">
          Waiting for a burner. The Chief of Staff fires the rail oldest first.
        </p>
      </Section>
    );
  }
  return (
    <Section title="At the pass">
      <p className="text-body text-ink-muted">
        {place.prCount === 0
          ? "Up at the pass, no pull request linked yet."
          : `Up at the pass: ${pullRequests(place.prCount)} ready to taste.`}
      </p>
    </Section>
  );
}

/** The ticket's runs, newest first: who took it, how it went. */
function Runs({ issueKey }: { issueKey: string }) {
  const client = useFogond();
  const runs = useQuery({
    queryKey: keys.activity({ issue: issueKey, limit: RUN_LIMIT }),
    queryFn: () =>
      client.get<{ runs: ActivityRun[]; next_cursor: string | null }>(
        buildPath(["activity"], { issue: issueKey, limit: RUN_LIMIT }),
      ),
  });
  return (
    <Section title="Runs" count={runs.data?.runs.length}>
      {runs.isError ? (
        <FogondErrorNotice
          error={runs.error}
          onRetry={() => void runs.refetch()}
          words={RUNS_ERRORS}
        />
      ) : runs.data === undefined ? (
        <ListSkeleton label="Runs" rows={3} twoLine leading />
      ) : runs.data.runs.length === 0 ? (
        <EmptyState
          variant="inline"
          title="No runs yet"
          description="No station has worked on this issue."
        />
      ) : (
        <TicketLog label="Runs" entries={runs.data.runs.map(turn)} />
      )}
    </Section>
  );
}

/** The ways out of the ticket: its pass once it is there, and its project's chat; nothing without either. */
function ways(issueKey: string, issue: IssueRef | null): ReactNode {
  const project = issue?.project ?? null;
  // The pass is where a human decides: offered only once the issue is there.
  const atPass = issue?.status === "ready_for_human";
  if (!atPass && project === null) {
    return undefined;
  }
  return (
    <>
      {project === null ? null : (
        <Button asChild size="lg">
          <Link to={`/chat/${encodeURIComponent(project)}`}>Ask in the chat</Link>
        </Button>
      )}
      {atPass ? (
        <Button asChild size="lg">
          <Link to={`/pass/${issueKey}`}>Open the pass</Link>
        </Button>
      ) : null}
    </>
  );
}

/** Props of {@link IssueDetail}. */
export interface IssueDetailProps {
  issueKey: string;
  /** What the board knows of the issue (null when it is not on the board). */
  issue: IssueRef | null;
  /** Where it stands on the board: the rail, a burner, the pass; null when the board does not hold it. */
  place: IssuePlace | null;
  /**
   * `panel`: beside the board on a wide window; the board stays usable and Esc closes it. `sheet`: over the board
   * on a narrow window, holding the focus until it closes.
   */
  presentation: "panel" | "sheet";
  onClose: () => void;
}

/**
 * One issue as the reference's ticket panel: the paper ticket taken off the rail (key, title, how old, its project)
 * under a bar with its status, the station that holds it standing on its stove, its runs as the ticket's log with
 * each station's character, and the ways out (its pass, its chat). The same data as the board and Activity hold.
 */
export function IssueDetail({ issueKey, issue, place, presentation, onClose }: IssueDetailProps) {
  const title = issue?.title ?? "Untitled issue";
  const heading = `${issueKey} ${title}`;
  const where =
    place?.kind === "rail" && place.repo !== null
      ? `for ${place.repo}`
      : issue === null
        ? undefined
        : `for ${issue.project}`;
  const bar =
    issue === null ? (
      <span className="text-body-sm text-ink-faint">Not on the board</span>
    ) : (
      <StatusBadge
        status={issueStatus(issue.status)}
        label={issueStatusLabel(issue.status)}
        size="sm"
      />
    );
  const body = (
    // The ticket's width (28 rem) for the paper, the stove and the runs alike: one column with one pair of edges.
    // The docked panel is narrower than that; the full-width sheet of a narrow window centres it.
    <div
      className={`flex w-full max-w-md min-w-0 flex-col gap-6 ${presentation === "sheet" ? "mx-auto" : ""}`}
    >
      <TicketPaper issueKey={issueKey} title={title} meta={age(place)} footer={where} titleHidden />
      {place === null ? null : <Where place={place} />}
      <Runs issueKey={issueKey} />
    </div>
  );
  const footer = ways(issueKey, issue);
  if (presentation === "panel") {
    return (
      <SidePanel label={issueKey} title={heading} bar={bar} footer={footer} onClose={onClose}>
        {body}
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
      title={heading}
      bar={bar}
      footer={footer}
    >
      <section aria-label={issueKey}>{body}</section>
    </Sheet>
  );
}
