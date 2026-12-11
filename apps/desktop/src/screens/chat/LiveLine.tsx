import { buildPath, keys } from "@fogon/fogond-client";
import {
  Button,
  EmptyState,
  roleInk,
  Section,
  Skeleton,
  StationAvatar,
  stationCharacterState,
  stationName,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router";
import { useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { byAttention, LINE_ERRORS, type LineCard } from "../line/shared.tsx";

/**
 * "Live from the line" beside the chat on a very wide window (Andrew's ChiefChat): each station with the last thing
 * it did, the cooking ones first and in full ink, the rest quiet; then the way to the line. Read-only, like the line:
 * the chat is where you ask. It reads the same `/v1/line` board the line does, so the same events refresh it.
 */
export function LiveLine() {
  const client = useFogond();
  const query = useQuery({
    queryKey: keys.line(),
    queryFn: () => client.get<{ stations: LineCard[] }>(buildPath(["line"])),
  });
  const stations = query.data === undefined ? undefined : byAttention(query.data.stations);
  return (
    <div className="flex min-h-full flex-col gap-6">
      <Section title="Live from the line">
        {query.isError ? (
          <FogondErrorNotice
            error={query.error}
            words={LINE_ERRORS}
            onRetry={() => void query.refetch()}
          />
        ) : stations === undefined ? (
          <div aria-busy="true" className="flex flex-col gap-3">
            <span className="sr-only">Loading the line</span>
            <Skeleton className="h-12" />
            <Skeleton className="h-12" />
          </div>
        ) : stations.length === 0 ? (
          <EmptyState
            title="No station on the line"
            description="The brigade's stations show up here once they are set up."
          />
        ) : (
          <ul aria-label="Live from the line" className="flex flex-col">
            {stations.map((card) => (
              <LiveStation key={card.agent} card={card} />
            ))}
          </ul>
        )}
      </Section>
      <Button asChild size="lg" className="mt-auto w-full">
        <Link to="/line">Watch the line</Link>
      </Button>
    </div>
  );
}

function LiveStation({ card }: { card: LineCard }) {
  const cooking = card.state === "cooking";
  const last = card.last_actions.at(-1);
  const character = stationCharacterState(card.state);
  return (
    <li
      data-cooking={cooking}
      className={`flex min-w-0 items-start gap-3 border-b border-line-divider py-3 last:border-b-0`}
    >
      <StationAvatar
        station={card.role}
        agent={card.agent}
        size="lg"
        {...(character === undefined ? {} : { state: character })}
      />
      <div className="flex min-w-0 flex-col gap-0.5">
        <span className={`truncate text-body-sm font-semibold ${roleInk(card.role, card.agent)}`}>
          {stationName(card.agent)}
        </span>
        <span
          className={`line-clamp-2 text-body-sm ${cooking ? "text-ink-foreground" : "text-ink-muted"}`}
        >
          {last === undefined ? "Nothing yet" : last.text}
        </span>
      </div>
    </li>
  );
}
