import { Ember, stationEmberState } from "@fogon/brand";
import { Card, Chip } from "@fogon/ui";
import { Link } from "react-router";
import { SafeText } from "../chat/SafeText.tsx";
import { type LineCard, roleLabel, stateLabel, timeOf } from "./shared.tsx";

/** One station of the board: who, what state, which issue and branch, and its last action lines. */
export function Station({ card }: { card: LineCard }) {
  const { agent, role, state, issue, branch, last_actions: actions } = card;
  const last = actions.at(-1);
  return (
    <li aria-label={`${agent} station`} className="list-none">
      <Card className="flex h-full flex-col gap-3">
        <div className="flex items-center gap-3">
          <Ember
            station={role === "qa" ? "qa" : role}
            state={stationEmberState(state)}
            size={40}
            label={`${agent}: ${stateLabel(state)}`}
          />
          <div className="min-w-0 flex-1">
            <Link
              to={`/line/${encodeURIComponent(agent)}`}
              aria-label={`Open ${agent}`}
              className="font-medium text-ink-foreground hover:underline"
            >
              {roleLabel(role)}
            </Link>
            <p className="truncate font-mono text-label text-ink-muted">{agent}</p>
          </div>
          <Chip
            tone={
              state === "cooking" ? "running" : state === "waiting_on_you" ? "warning" : "neutral"
            }
          >
            {stateLabel(state)}
          </Chip>
        </div>
        {issue === null ? (
          <p className="text-body-sm text-ink-muted">Nothing on this station</p>
        ) : (
          <div className="text-body-sm">
            <span className="font-mono">{issue.key}</span>
            {issue.title === null ? null : (
              <p className="text-ink-foreground">
                <SafeText text={issue.title} />
              </p>
            )}
            {branch === null ? null : (
              <p className="font-mono text-label text-ink-muted">{branch}</p>
            )}
          </div>
        )}
        {actions.length === 0 ? null : (
          <ul aria-label={`Last actions of ${agent}`} className="flex flex-col gap-1 text-body-sm">
            {actions.map((a) => (
              <li key={a.seq} className="truncate text-ink-muted">
                <SafeText text={a.text} />
              </li>
            ))}
          </ul>
        )}
        {last === undefined || timeOf(last.at) === "" ? null : (
          <p className="text-label text-ink-muted">Last activity {timeOf(last.at)}</p>
        )}
      </Card>
    </li>
  );
}
