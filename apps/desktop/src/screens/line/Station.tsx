import { Ember, stationEmberState } from "@fogon/brand";
import { IssueLink, stationName, Timestamp, useChangeFlash } from "@fogon/ui";
import { GitBranch } from "lucide-react";
import { routerLink } from "../../app/links.tsx";
import { ActionSummary } from "./actions.tsx";
import { type LineCard, StationBadge } from "./shared.tsx";

/**
 * One station of the line, as one row of the board: Ember and the station's name with its state, what it is
 * cooking, and its last action lines. The whole row opens the station.
 *
 * The row is a grid over its list's width (a container query, so the sidebar's width counts): below 48rem the
 * actions go under the name; from 48rem they take their own column beside it.
 */
export function Station({ card }: { card: LineCard }) {
  const { agent, role, state, issue, branch, last_actions: actions } = card;
  const name = stationName(agent);
  const roleName = stationName(role);
  const at = actions.at(-1)?.at ?? null;
  // The row takes the ember fill when the station's state changes, like the rows of Service and Activity.
  const { className: flash, ...changed } = useChangeFlash(state);
  return (
    <li
      aria-label={`${agent} station`}
      {...changed}
      className={[
        flash,
        "relative grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-start gap-x-6 gap-y-2 px-4 py-3 transition-colors hover:bg-surface-raised/50 has-[a:focus-visible]:bg-surface-raised/50 @3xl:grid-cols-[minmax(0,5fr)_minmax(0,4fr)_auto]",
      ]
        .filter(Boolean)
        .join(" ")}
    >
      <div className="flex min-w-0 items-start gap-3">
        {/* The badge says the state in words; Ember carries it in motion. */}
        <span aria-hidden className="flex shrink-0">
          <Ember station={role} state={stationEmberState(state)} size={36} />
        </span>
        <div className="flex min-w-0 flex-1 flex-col">
          <div className="flex h-6 min-w-0 items-center gap-2">
            {/* The name is the row's link, stretched over the whole row; its accessible name is the name shown. */}
            {routerLink({
              href: `/line/${encodeURIComponent(agent)}`,
              className:
                "truncate rounded-control text-body font-medium text-ink-foreground after:absolute after:inset-0 after:content-['']",
              children: name,
            })}
            {roleName === name ? null : (
              <span className="min-w-0 truncate text-body-sm text-ink-faint">{roleName}</span>
            )}
            <StationBadge state={state} size="sm" />
          </div>
          <div className="flex h-5 min-w-0 items-center gap-3 text-body-sm">
            {issue === null ? (
              <span className="truncate text-ink-faint">Nothing on this station</span>
            ) : (
              <IssueLink issueKey={issue.key} title={issue.title ?? undefined} />
            )}
            {branch === null ? null : (
              <span className="hidden shrink-0 items-center gap-1 font-mono text-label text-ink-faint @5xl:inline-flex">
                <GitBranch aria-hidden size={14} strokeWidth={1.75} />
                {branch}
              </span>
            )}
          </div>
        </div>
      </div>
      {actions.length === 0 ? null : (
        <ul
          aria-label={`Last actions of ${agent}`}
          className="col-span-2 row-start-2 flex min-w-0 flex-col pl-12 @3xl:col-span-1 @3xl:col-start-2 @3xl:row-start-1 @3xl:pt-0.5 @3xl:pl-0"
        >
          {actions.map((a) => (
            <li key={a.seq} className="min-w-0">
              <ActionSummary text={a.text} failed={a.failed} />
            </li>
          ))}
        </ul>
      )}
      {at === null ? null : (
        <Timestamp
          at={at}
          className="col-start-2 row-start-1 flex h-6 items-center text-label text-ink-faint @3xl:col-start-3"
        />
      )}
    </li>
  );
}
