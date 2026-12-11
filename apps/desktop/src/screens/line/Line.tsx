import { Ember } from "@fogon/brand";
import { buildPath, type components, keys } from "@fogon/fogond-client";
import {
  Button,
  EmptyState,
  InlineCode,
  Page,
  PageHeader,
  Skeleton,
  StatusPill,
  stationStatus,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link, useParams, useSearchParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { useWindowAtLeast } from "../service/kitchen-pill.ts";
import { Station } from "./Station.tsx";
import { StationDetail } from "./StationDetail.tsx";
import { byAttention, LINE_ERRORS, lineSummary } from "./shared.tsx";
import { Watching } from "./Watching.tsx";

type Board = { stations: components["schemas"]["LineCard"][] };

/** The line: every station, or one agent's station when the route names it. */
export function Line() {
  const { agent } = useParams();
  return agent === undefined ? <Board /> : <StationDetail agent={agent} />;
}

/**
 * The board's grid: panels of at least 320 px that share the row (`auto-fit`), so the v1 brigade's four stations fill
 * an ultrawide instead of leaving an empty column; `stationsWide` caps each panel so a lone station never spans it.
 */
const GRID = "grid grid-cols-[repeat(auto-fit,minmax(min(100%,320px),1fr))] gap-3";

/** At most 36 rem per panel (and the gaps between them). */
function stationsWide(count: number): string {
  return `calc(${count} * 36rem + ${Math.max(count - 1, 0)} * 0.75rem)`;
}

/** The board watching `agent`, keeping the rest of the address. */
function watchHref(params: URLSearchParams, agent: string): string {
  const next = new URLSearchParams(params);
  next.set("watch", agent);
  return `/line?${next.toString()}`;
}

function Board() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  // The Watching panel sits beside the board from 1100 px; below it a station opens its own page.
  const wide = useWindowAtLeast(1100);
  const [params] = useSearchParams();
  const query = useQuery({
    queryKey: keys.line(),
    queryFn: () => client.get<Board>(buildPath(["line"])),
    enabled: ready,
  });
  const stations = query.data?.stations;
  const ordered = stations === undefined ? [] : byAttention(stations);
  // The station in `?watch=`, else the one that needs a look first.
  const watchParam = params.get("watch");
  const watched = ordered.find((card) => card.agent === watchParam) ?? ordered[0];
  const states = stations?.map((card) => card.state) ?? [];
  const cooking = states.some((state) => stationStatus(state) === "cooking");
  const waiting = states.some((state) => stationStatus(state) === "waiting");

  const header = (
    <PageHeader
      title="The line"
      status={
        stations === undefined || stations.length === 0 ? undefined : (
          <StatusPill status={cooking ? "cooking" : waiting ? "waiting" : "idle"}>
            {lineSummary(states)}
          </StatusPill>
        )
      }
      description="Watch every station live. Read-only: to change something, tell the Chief of Staff."
      actions={
        <Button asChild variant="primary" size="lg">
          <Link to="/chat">Talk to the Chief of Staff</Link>
        </Button>
      }
    />
  );

  const watching = wide && watched !== undefined && !query.isError;
  return (
    <Page
      header={header}
      {...(watching
        ? {
            aside: <Watching key={watched.agent} card={watched} />,
            asideLabel: "Watching",
            asideBelow: "hidden" as const,
          }
        : {})}
    >
      {query.isError ? (
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={LINE_ERRORS}
        />
      ) : stations === undefined ? (
        <div aria-busy="true" className={GRID}>
          <span className="sr-only">Loading the stations</span>
          {[0, 1, 2, 3].map((n) => (
            <Skeleton key={n} className="h-56 rounded-panel" />
          ))}
        </div>
      ) : stations.length === 0 ? (
        <EmptyState
          variant="page"
          media={<Ember size={56} label="An empty kitchen" />}
          title="No stations yet"
          description={<InlineCode text="The factory has no agents; add them in `factory.yaml`." />}
        />
      ) : (
        <div className="@container">
          <ul
            aria-label="Stations"
            className={GRID}
            style={{ maxWidth: stationsWide(ordered.length) }}
          >
            {ordered.map((card) => (
              <Station
                key={card.agent}
                card={card}
                watched={watching && card.agent === watched.agent}
                {...(watching ? { watchHref: watchHref(params, card.agent) } : {})}
              />
            ))}
          </ul>
        </div>
      )}
    </Page>
  );
}
