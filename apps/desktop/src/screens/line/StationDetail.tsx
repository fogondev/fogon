import { buildPath, type components, keys, MAX_ACTION_LINES } from "@fogon/fogond-client";
import {
  Breadcrumb,
  formatCount,
  IssueLink,
  Page,
  ProfileHeader,
  roleInk,
  Section,
  StationAvatar,
  stationCharacterState,
  stationName,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { GitBranch } from "lucide-react";
import { useFogond } from "../../app/connection.tsx";
import { routerLink } from "../../app/links.tsx";
import { editCounts } from "./actions.tsx";
import { issueHref, type LineCard, StationBadge } from "./shared.tsx";
import { FilesTouched, OrdersNote, useStationActions, WatchLog } from "./watch.tsx";

/**
 * A station's own page: the Watching panel's anatomy at full width (Andrew's LiveLine aside, one way to watch a
 * station). The character at the portrait size with the name in its colour, its state, what it is on and the branch;
 * the whole log of its current or latest run numbered in the well, each line with its time, the cursor while it
 * cooks; beside it the files it touched with their edits and the note that only the Chief of Staff takes orders.
 */
export function StationDetail({ agent }: { agent: string }) {
  const client = useFogond();
  const query = useStationActions(agent);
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
  const role = card?.role ?? agent;
  const roleName = stationName(role);
  const state =
    card?.state ?? kitchen.data?.stations.find((station) => station.agent === agent)?.state;
  const title = card?.issue?.key === issue ? (card?.issue?.title ?? undefined) : undefined;
  const branch = card?.branch ?? null;
  const cooking = state !== undefined && stationCharacterState(state) === "cooking";

  const data = query.data;
  const capped = (data?.actions.length ?? 0) >= MAX_ACTION_LINES;
  const files = data === undefined || data.run === null ? [] : data.files_touched;

  // A page about one station: held at the focus measure and centred, its bar lined up with it.
  return (
    <Page
      width="focus"
      header={
        <ProfileHeader
          breadcrumb={
            <Breadcrumb
              items={[{ label: "The line", href: "/line" }, { label: name }]}
              renderLink={routerLink}
            />
          }
          media={
            <StationAvatar
              station={role}
              agent={agent}
              state={state === undefined ? undefined : stationCharacterState(state)}
              size="hero"
            />
          }
          title={<span className={roleInk(role, agent)}>{name}</span>}
          station={role}
          subtitle={roleName === name ? undefined : roleName}
          status={state === undefined ? undefined : <StationBadge state={state} size="sm" />}
          description={
            issue === null && branch === null ? undefined : (
              <span className="flex min-w-0 flex-wrap items-center gap-x-4 gap-y-1">
                {issue === null ? null : (
                  <IssueLink
                    issueKey={issue}
                    title={title}
                    href={issueHref(issue)}
                    renderLink={routerLink}
                  />
                )}
                {branch === null ? null : (
                  <span className="inline-flex min-w-0 items-center gap-1.5 font-mono text-body-sm text-ink-faint">
                    <GitBranch aria-hidden size={14} strokeWidth={1.75} className="shrink-0" />
                    <span className="truncate">{branch}</span>
                  </span>
                )}
              </span>
            )
          }
        />
      }
    >
      <section aria-label={`Station ${agent}`} className="@container min-w-0">
        {/* One column; from 56 rem the files and the note stand beside the log. The focus measure keeps the log
            at a terminal's width on an ultrawide instead of stretching its lines away from their times. */}
        <div className="grid min-w-0 grid-cols-1 items-start gap-8 @4xl:grid-cols-[minmax(0,1fr)_minmax(18rem,24rem)] @min-[80rem]:grid-cols-[minmax(0,1fr)_26rem] @min-[80rem]:gap-12">
          <Section
            title="Actions"
            count={data?.run === null ? undefined : data?.actions.length}
            description={
              capped ? (
                <span role="status">
                  Showing the newest {formatCount(MAX_ACTION_LINES)} actions
                </span>
              ) : undefined
            }
          >
            <WatchLog agent={agent} query={query} cooking={cooking} times />
          </Section>
          <div className="flex min-w-0 flex-col gap-8 @4xl:sticky @4xl:top-6">
            {files.length === 0 ? null : (
              <Section title="Files touched" count={files.length}>
                <FilesTouched
                  files={files}
                  edits={editCounts(data?.actions.map((a) => a.text) ?? [])}
                  label="Files touched"
                />
              </Section>
            )}
            <OrdersNote project={card?.issue?.project} />
          </div>
        </div>
      </section>
    </Page>
  );
}
