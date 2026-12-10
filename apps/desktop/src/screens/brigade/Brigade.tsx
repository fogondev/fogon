import { Ember } from "@fogon/brand";
import { buildPath, type components, keys } from "@fogon/fogond-client";
import { EmptyState, PageTitle, Skeleton } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { SafeText } from "../chat/SafeText.tsx";
import { BrigadeError } from "./errors.tsx";
import { StationDetail } from "./StationDetail.tsx";

type Station = components["schemas"]["Station"];

/** The brigade (read-only): every station, or one agent's detail when the route names it. */
export function Brigade() {
  const { agent } = useParams();
  return (
    <main className="flex flex-col gap-4 p-8">
      <PageTitle>Brigade</PageTitle>
      {agent === undefined ? <List /> : <StationDetail agent={agent} />}
    </main>
  );
}

function List() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.brigade(),
    queryFn: () => client.get<{ stations: Station[] }>(buildPath(["brigade"])),
    enabled: ready,
  });
  if (query.isError) {
    return <BrigadeError error={query.error} onRetry={() => void query.refetch()} />;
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
    <ul aria-label="Stations" className="flex flex-col divide-y divide-surface-border">
      {query.data.stations.map((station) => (
        <li key={station.name} className="flex items-center gap-4 py-3">
          <Ember station={station.name} size={40} />
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <Link
              to={`/brigade/${encodeURIComponent(station.name)}`}
              className="font-medium text-ink-foreground underline-offset-2 hover:underline"
            >
              <SafeText text={station.display_name ?? station.name} />
            </Link>
            {station.tagline === null ? null : (
              <p className="text-body-sm text-ink-muted">
                <SafeText text={station.tagline} />
              </p>
            )}
          </div>
          <dl className="flex gap-4 text-label text-ink-muted">
            <Fact label="Role" value={station.role} />
            <Fact label="Provider" value={station.provider} />
            <Fact label="Runtime" value={station.runtime} />
          </dl>
        </li>
      ))}
    </ul>
  );
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-col">
      <dt>{label}</dt>
      <dd className="text-body-sm text-ink-foreground">{value}</dd>
    </div>
  );
}
