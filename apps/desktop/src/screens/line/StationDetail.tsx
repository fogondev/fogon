import { buildPath, type components, keys, MAX_ACTION_LINES } from "@fogon/fogond-client";
import {
  Breadcrumb,
  Card,
  EmptyState,
  formatCount,
  IssueLink,
  List,
  ListRow,
  ListSkeleton,
  Page,
  PageHeader,
  PathText,
  Section,
  StationAvatar,
  stationCharacterState,
  stationName,
  Timeline,
  type TimelineItem,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { FileCode } from "lucide-react";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { ActionIcon, actionParts, editCounts } from "./actions.tsx";
import { issueHref, LINE_ERRORS, type LineCard, StationBadge } from "./shared.tsx";

type StationActions = {
  agent: string;
  run: string | null;
  issue: string | null;
  actions: components["schemas"]["ActionLine"][];
  files_touched: string[];
};

/** The full action log of an agent's current or latest run, and the files it touched. */
export function StationDetail({ agent }: { agent: string }) {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.lineActions(agent),
    queryFn: () => client.get<StationActions>(buildPath(["line", agent, "actions"])),
    enabled: ready,
  });
  // The station's state and its issue's title come from what the app already holds (the line board, the sidebar's
  // kitchen state): read from the cache, never asked again here, so this page fetches only its actions.
  const board = useQuery({
    queryKey: keys.line(),
    queryFn: () => client.get<{ stations: LineCard[] }>(buildPath(["line"])),
    enabled: false,
  });
  const kitchen = useQuery({
    queryKey: keys.kitchenState(),
    queryFn: () =>
      client.get<components["schemas"]["KitchenState"]>(buildPath(["kitchen", "state"])),
    enabled: false,
  });
  const name = stationName(agent);
  const issue = query.data?.run === null ? null : (query.data?.issue ?? null);
  const card = board.data?.stations.find((station) => station.agent === agent);
  const state =
    card?.state ?? kitchen.data?.stations.find((station) => station.agent === agent)?.state;
  const title = card?.issue?.key === issue ? (card?.issue?.title ?? undefined) : undefined;

  return (
    <Page
      header={
        <PageHeader
          breadcrumb={
            <Breadcrumb
              items={[{ label: "The line", href: "/line" }, { label: name }]}
              renderLink={routerLink}
            />
          }
          leading={
            <StationAvatar
              station={card?.role ?? agent}
              agent={agent}
              state={state === undefined ? undefined : stationCharacterState(state)}
              size="xl"
            />
          }
          title={name}
          description={
            state === undefined && issue === null ? undefined : (
              <span className="flex min-w-0 items-center gap-2">
                {state === undefined ? null : <StationBadge state={state} size="sm" />}
                {issue === null ? null : (
                  <IssueLink
                    issueKey={issue}
                    title={title}
                    href={issueHref(issue)}
                    renderLink={routerLink}
                  />
                )}
              </span>
            )
          }
        />
      }
    >
      <section aria-label={`Station ${agent}`} className="flex min-w-0 flex-col gap-8">
        {query.isError ? (
          <FogondErrorNotice
            error={query.error}
            onRetry={() => void query.refetch()}
            words={LINE_ERRORS}
          />
        ) : query.data === undefined ? (
          <ListSkeleton label="Actions" rows={6} leading />
        ) : (
          <Log data={query.data} />
        )}
      </section>
    </Page>
  );
}

/** An action line as a timeline event: the kind's icon, the verb, and its object in mono. */
function timelineItem(line: StationActions["actions"][number]): TimelineItem {
  const parts = actionParts(line.text);
  return {
    id: String(line.seq),
    at: line.at ?? "",
    icon: <ActionIcon kind={parts.kind} />,
    text: (
      <span className={line.failed ? "text-status-failed" : "text-ink-foreground"}>
        {parts.verb}
      </span>
    ),
    ...(parts.object === null
      ? {}
      : { object: parts.object, objectKind: parts.objectKind ?? undefined }),
  };
}

function Log({ data }: { data: StationActions }) {
  if (data.run === null) {
    return (
      <EmptyState
        title="No run to show yet"
        description="This station has not run since the daemon started."
      />
    );
  }
  const edits = editCounts(data.actions.map((a) => a.text));
  const capped = data.actions.length >= MAX_ACTION_LINES;
  return (
    // One column; from 56rem of page width, the files touched stand beside the log and take what it leaves. From
    // 100rem (a 2560 px window) both keep a readable width side by side instead of drifting to the two edges.
    <div className="@container">
      <div className="grid min-w-0 grid-cols-1 items-start gap-8 @4xl:grid-cols-[minmax(0,3fr)_minmax(17.5rem,2fr)] @min-[100rem]:grid-cols-[minmax(0,var(--fogon-page-max-reading))_minmax(20rem,40rem)] @min-[100rem]:gap-12">
        <Section
          title="Actions"
          count={data.actions.length}
          description={
            capped ? (
              <span role="status">Showing the newest {formatCount(MAX_ACTION_LINES)} actions</span>
            ) : undefined
          }
          className="max-w-(--fogon-page-max-reading)"
        >
          {data.actions.length === 0 ? (
            <EmptyState title="No actions yet" description="Its steps show up here as it works." />
          ) : (
            <Timeline items={data.actions.map(timelineItem)} />
          )}
        </Section>
        {data.files_touched.length === 0 ? null : (
          <Section
            title="Files touched"
            count={data.files_touched.length}
            className="@4xl:sticky @4xl:top-6"
          >
            <Card padding="list">
              <List label="Files touched">
                {data.files_touched.map((file) => {
                  const count = edits.get(file) ?? 0;
                  return (
                    <ListRow
                      key={file}
                      leading={
                        <FileCode
                          aria-hidden
                          size={16}
                          strokeWidth={1.75}
                          className="text-ink-faint"
                        />
                      }
                      title={<PathText path={file} />}
                      trailing={
                        count === 0
                          ? undefined
                          : `${formatCount(count)} ${count === 1 ? "edit" : "edits"}`
                      }
                    />
                  );
                })}
              </List>
            </Card>
          </Section>
        )}
      </div>
    </div>
  );
}
