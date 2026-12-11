import {
  Button,
  IssueLink,
  StationAvatar,
  stationCharacterState,
  stationName,
  TerminalTail,
  Timestamp,
  useChangeFlash,
} from "@fogon/ui";
import { stationRole } from "@fogon/ui-tokens/roles";
import { Eye, GitBranch } from "lucide-react";
import { routerLink } from "../../app/links.tsx";
import { TerminalAction } from "./actions.tsx";
import { type LineCard, StationBadge } from "./shared.tsx";

/** The edge of the watched station's card: its role's colour. Static, so Tailwind sees them. */
const WATCHED_EDGE: Readonly<Record<string, string>> = {
  "chief-of-staff": "border-role-chief-of-staff",
  developer: "border-role-developer",
  qa: "border-role-qa",
  "ci-gate": "border-role-ci-gate",
  architect: "border-role-architect",
  devops: "border-role-devops",
  ciso: "border-role-ciso",
};

/**
 * One station of the line, as a panel of the board's grid (Andrew's LiveLine): its character, its name and state,
 * what it is cooking, and the tail of its log in the well. The name is the card's link to the station; on a wide
 * window "Watch" opens it in the Watching panel beside the board instead.
 */
export function Station({
  card,
  watched = false,
  onWatch,
}: {
  card: LineCard;
  /** The station shown in the Watching panel: raised, with an edge in its role's colour. */
  watched?: boolean;
  /** Watch it beside the board; only offered while the panel is there. */
  onWatch?: () => void;
}) {
  const { agent, role, state, issue, branch, last_actions: actions } = card;
  const name = stationName(agent);
  const roleName = stationName(role);
  const at = actions.at(-1)?.at ?? null;
  // The card takes the ember fill when the station's state changes, like the burners of Service.
  const { className: flash, ...changed } = useChangeFlash(state);
  return (
    <li
      aria-label={`${agent} station`}
      data-watched={watched ? "true" : undefined}
      {...changed}
      className={[
        flash,
        "relative flex min-w-0 flex-col gap-3 rounded-panel border p-4 transition-colors",
        watched
          ? `bg-surface-raised ${WATCHED_EDGE[stationRole(role, agent)] ?? "border-primary"}`
          : "border-surface-border bg-surface-card hover:border-line-control has-[a:focus-visible]:border-line-control",
      ]
        .filter(Boolean)
        .join(" ")}
    >
      <div className="flex min-w-0 items-start gap-3">
        {/* The character shows the state; the badge says it in words. */}
        <StationAvatar
          station={role}
          agent={agent}
          state={stationCharacterState(state)}
          size="xl"
        />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <div className="flex min-h-6 min-w-0 items-center gap-2">
            {/* The name is the card's link, stretched over the whole card; its accessible name is the name shown. */}
            {routerLink({
              href: `/line/${encodeURIComponent(agent)}`,
              className:
                "truncate rounded-control text-body-lg font-semibold text-ink-foreground after:absolute after:inset-0 after:rounded-panel after:content-['']",
              children: name,
            })}
            {roleName === name ? null : (
              <span className="min-w-0 truncate text-body-sm text-ink-faint">{roleName}</span>
            )}
          </div>
          <div className="flex min-h-5 min-w-0 items-center text-body-sm">
            {issue === null ? (
              <span className="truncate text-ink-faint">Nothing on this station</span>
            ) : (
              <IssueLink issueKey={issue.key} title={issue.title ?? undefined} />
            )}
          </div>
        </div>
        <StationBadge state={state} size="sm" />
      </div>
      {actions.length === 0 ? (
        <p className="rounded-control border border-dashed border-surface-border px-3 py-2 text-body-sm text-ink-faint">
          No actions yet
        </p>
      ) : (
        <TerminalTail
          label={`Last actions of ${agent}`}
          lines={actions.map((a) => ({
            id: a.seq,
            text: <TerminalAction text={a.text} failed={a.failed} />,
            failed: a.failed,
          }))}
          live={stationCharacterState(state) === "cooking"}
        />
      )}
      <div className="flex min-h-6 min-w-0 items-center gap-3 text-label text-ink-faint">
        {branch === null ? null : (
          <span className="inline-flex min-w-0 items-center gap-1 font-mono">
            <GitBranch aria-hidden size={14} strokeWidth={1.75} className="shrink-0" />
            <span className="truncate">{branch}</span>
          </span>
        )}
        {at === null ? null : <Timestamp at={at} className="shrink-0" />}
        {onWatch === undefined || watched ? null : (
          // Above the card's stretched link, so it takes its own click.
          <Button
            variant="ghost"
            size="xs"
            onClick={onWatch}
            aria-label={`Watch ${name} beside the line`}
            className="relative ml-auto"
          >
            <Eye aria-hidden size={14} strokeWidth={1.75} />
            Watch
          </Button>
        )}
      </div>
    </li>
  );
}
