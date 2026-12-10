import { buildPath, type components, keys } from "@fogon/fogond-client";
import { EmptyState, PageTitle, Skeleton } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { Station } from "./Station.tsx";
import { StationDetail } from "./StationDetail.tsx";
import { ErrorNotice } from "./shared.tsx";

type Board = { stations: components["schemas"]["LineCard"][] };

/** The line: every station, or one agent's station when the route names it. */
export function Line() {
  const { agent } = useParams();
  return (
    <main className="flex flex-col gap-4 p-8">
      <PageTitle>The line</PageTitle>
      {agent === undefined ? <Board /> : <StationDetail agent={agent} />}
    </main>
  );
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
  if (query.isError) {
    return <ErrorNotice error={query.error} onRetry={() => void query.refetch()} />;
  }
  if (query.data === undefined) {
    return <Skeleton className="h-32 w-full" />;
  }
  if (query.data.stations.length === 0) {
    return (
      <EmptyState
        title="No stations yet"
        description="The factory has no agents; add them in factory.yaml."
      />
    );
  }
  return (
    <ul aria-label="Stations" className="grid grid-cols-1 gap-4 md:grid-cols-2">
      {query.data.stations.map((card) => (
        <Station key={card.agent} card={card} />
      ))}
    </ul>
  );
}
