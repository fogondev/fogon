import {
  IssueLink,
  roleInk,
  Section,
  StationAvatar,
  stationCharacterState,
  stationName,
} from "@fogon/ui";
import { routerLink } from "../../app/links.tsx";
import { type LineCard, StationBadge } from "./shared.tsx";
import { FilesTouched, OrdersNote, useStationActions, WatchLog } from "./watch.tsx";

/** How many of the newest action lines the panel shows; the station's page has the whole log. */
const TAIL = 14;

/**
 * The Watching panel beside the line (Andrew's LiveLine aside): the watched station's character and name, what it
 * is on, the tail of its log numbered with the cursor while it cooks, the files it touched, and the reminder that only
 * the Chief of Staff takes orders. The station's page is the same anatomy at full width (`watch.tsx`).
 */
export function Watching({ card }: { card: LineCard }) {
  const { agent, role, state, issue, branch } = card;
  const query = useStationActions(agent);
  const name = stationName(agent);
  const data = query.data;
  const cooking = stationCharacterState(state) === "cooking";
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
      <WatchLog agent={agent} query={query} cooking={cooking} tail={TAIL} />
      {data === undefined || data.files_touched.length === 0 ? null : (
        <Section title="Files touched" count={data.files_touched.length}>
          <FilesTouched files={data.files_touched} label="Files touched beside the line" />
        </Section>
      )}
      <OrdersNote project={issue?.project} className="mt-auto" />
    </>
  );
}
