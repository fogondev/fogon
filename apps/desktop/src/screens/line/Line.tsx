import { Ember } from "@fogon/brand";
import { buildPath, type components, keys } from "@fogon/fogond-client";
import { Card, EmptyState, InlineCode, ListSkeleton, Page, PageHeader } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { Station } from "./Station.tsx";
import { StationDetail } from "./StationDetail.tsx";
import { byAttention, LINE_ERRORS, lineSummary } from "./shared.tsx";

type Board = { stations: components["schemas"]["LineCard"][] };

/** The line: every station, or one agent's station when the route names it. */
export function Line() {
  const { agent } = useParams();
  return agent === undefined ? <Board /> : <StationDetail agent={agent} />;
}

function Board() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.line(),
    queryFn: () => client.get<Board>(buildPath(["line"])),
    enabled: ready,
  });
  const stations = query.data?.stations;
  const summary =
    stations === undefined || stations.length === 0
      ? undefined
      : lineSummary(stations.map((card) => card.state));

  return (
    <Page header={<PageHeader title="The line" description={summary} />}>
      {query.isError ? (
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={LINE_ERRORS}
        />
      ) : stations === undefined ? (
        <Card padding="none" className="py-2">
          <ListSkeleton label="Stations" rows={4} twoLine leading className="px-2" />
        </Card>
      ) : stations.length === 0 ? (
        <EmptyState
          variant="page"
          media={<Ember size={56} label="An empty kitchen" />}
          title="No stations yet"
          description={<InlineCode text="The factory has no agents; add them in `factory.yaml`." />}
        />
      ) : (
        <Card padding="none" className="@container overflow-hidden">
          <ul aria-label="Stations" className="flex flex-col divide-y divide-surface-border">
            {byAttention(stations).map((card) => (
              <Station key={card.agent} card={card} />
            ))}
          </ul>
        </Card>
      )}
    </Page>
  );
}
