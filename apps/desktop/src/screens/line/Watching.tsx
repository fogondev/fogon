import { buildPath, type components, keys } from "@fogon/fogond-client";
import {
  Button,
  Card,
  EmptyState,
  IssueLink,
  PathText,
  roleInk,
  Section,
  Skeleton,
  StationAvatar,
  stationCharacterState,
  stationName,
  TerminalTail,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { TerminalAction } from "./actions.tsx";
import { LINE_ERRORS, type LineCard, StationBadge } from "./shared.tsx";

type StationActions = {
  agent: string;
  run: string | null;
  issue: string | null;
  actions: components["schemas"]["ActionLine"][];
  files_touched: string[];
};

/** How many of the newest action lines the panel shows; the station's page has the whole log. */
const TAIL = 14;

/**
 * The Watching panel beside the line (Andrew's LiveLine aside): the watched station's character and name, what it
 * is on, the tail of its log numbered with the cursor while it cooks, the files it touched, and the reminder that only
 * the Chief of Staff takes orders. The same read as the station's page (`GET /v1/line/{agent}/actions`).
 */
export function Watching({ card }: { card: LineCard }) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const { agent, role, state, issue, branch } = card;
  const query = useQuery({
    queryKey: keys.lineActions(agent),
    queryFn: () => client.get<StationActions>(buildPath(["line", agent, "actions"])),
    enabled: ready,
  });
  const name = stationName(agent);
  const data = query.data;
  const lines = data?.actions.slice(-TAIL) ?? [];
  const cooking = stationCharacterState(state) === "cooking";
  const project = issue?.project;
  return (
    <>
      <Section title="Watching">
        <div className="flex min-w-0 items-center gap-3">
          <StationAvatar
            station={role}
            agent={agent}
            state={stationCharacterState(state)}
            size="2xl"
          />
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            {routerLink({
              href: `/line/${encodeURIComponent(agent)}`,
              className: `truncate rounded-control text-heading font-bold tracking-title hover:underline ${roleInk(role, agent)}`,
              children: name,
            })}
            <span className="self-start">
              <StationBadge state={state} size="sm" />
            </span>
          </div>
        </div>
        <div className="flex min-w-0 flex-col gap-1 text-body-sm">
          {issue === null ? (
            <span className="text-ink-faint">Nothing on this station</span>
          ) : (
            <IssueLink issueKey={issue.key} title={issue.title ?? undefined} wrap />
          )}
          {branch === null ? null : (
            <span className="truncate font-mono text-label text-ink-faint">{branch}</span>
          )}
        </div>
      </Section>
      {query.isError ? (
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={LINE_ERRORS}
        />
      ) : data === undefined ? (
        <div aria-busy="true" className="flex flex-col gap-2">
          <span className="sr-only">Loading the log</span>
          <Skeleton className="h-48 rounded-control" />
        </div>
      ) : data.run === null || lines.length === 0 ? (
        <EmptyState title="No actions yet" description="Its steps show up here as it works." />
      ) : (
        <TerminalTail
          label={`Log of ${agent}`}
          lines={lines.map((line) => ({
            id: line.seq,
            text: <TerminalAction text={line.text} failed={line.failed} />,
            failed: line.failed,
          }))}
          numbered
          live={cooking}
        />
      )}
      {data === undefined || data.files_touched.length === 0 ? null : (
        <Section title="Files touched" count={data.files_touched.length}>
          <ul aria-label="Files touched beside the line" className="flex flex-col gap-1.5">
            {data.files_touched.map((file) => (
              <li key={file} className="min-w-0">
                <PathText path={file} className="text-body-sm text-ink-muted" />
              </li>
            ))}
          </ul>
        </Section>
      )}
      <Card variant="panel" className="mt-auto flex flex-col gap-3">
        <p className="text-body-sm text-ink-muted">
          You can watch any station, but only the Chief of Staff takes orders. That keeps the
          brigade from getting mixed signals.
        </p>
        <Button asChild size="lg" className="w-full">
          <Link to={project === undefined ? "/chat" : `/chat/${encodeURIComponent(project)}`}>
            Ask the Chief of Staff about this
          </Link>
        </Button>
      </Card>
    </>
  );
}
