import { buildPath, type components, keys } from "@fogon/fogond-client";
import {
  Card,
  Chip,
  EmptyState,
  InlineCode,
  List,
  ListColumns,
  ListRow,
  ListSkeleton,
  Page,
  PageHeader,
  StationAvatar,
  stationName,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useParams } from "react-router";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";
import { BRIGADE_ERRORS } from "./errors.tsx";
import { StationDetail } from "./StationDetail.tsx";
import { displayName } from "./shared.tsx";

type Station = components["schemas"]["Station"];

/** The brigade (read-only): every station, or one agent's detail when the route names it. */
export function Brigade() {
  const { agent } = useParams();
  return agent === undefined ? <Stations /> : <StationDetail agent={agent} />;
}

function Stations() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.brigade(),
    queryFn: () => client.get<{ stations: Station[] }>(buildPath(["brigade"])),
    enabled: ready,
  });
  return (
    <Page
      header={
        <PageHeader
          title="Brigade"
          description={
            <InlineCode text="The stations that cook your issues. They come from `factory.yaml`." />
          }
        />
      }
    >
      {query.isError ? (
        <FogondErrorNotice
          error={query.error}
          onRetry={() => void query.refetch()}
          words={BRIGADE_ERRORS}
        />
      ) : (
        <Card padding="none">
          <ListColumns leading="w-7" title="Station" columns={COLUMNS} chevron />
          {query.data === undefined ? (
            <ListSkeleton label="Loading the stations" rows={4} twoLine leading className="p-1" />
          ) : query.data.stations.length === 0 ? (
            <EmptyState
              title="No stations yet"
              description={
                <InlineCode text="The factory has no agents; add them in `factory.yaml`." />
              }
            />
          ) : (
            <List label="Stations" className="p-1">
              {query.data.stations.map((station) => (
                <StationRow key={station.name} station={station} />
              ))}
            </List>
          )}
        </Card>
      )}
    </Page>
  );
}

/** The width of the provider and runtime columns, shared by the header and every row so they line up. */
const PROVIDER = "w-28";
const RUNTIME = "w-20";

/** The column names over the rows; the rows say the same to a screen reader. */
const COLUMNS = [
  { label: "Provider", width: PROVIDER },
  { label: "Runtime", width: RUNTIME },
];

function Meta({ label, value, width }: { label: string; value: string; width: string }) {
  return (
    <span className={`flex min-w-0 ${width}`}>
      <Chip size="sm" className="max-w-full">
        <span className="sr-only">{label} </span>
        <span className="truncate">{value}</span>
      </Chip>
    </span>
  );
}

function StationRow({ station }: { station: Station }) {
  const name = displayName(station);
  const role = stationName(station.role);
  // The role is worth a word only when the station's name does not already say it.
  const showRole = role !== name;
  const description =
    showRole || station.tagline !== null ? (
      <>
        {showRole && <span>{role}</span>}
        {showRole && station.tagline !== null && <span aria-hidden> · </span>}
        {station.tagline !== null && (
          // Plain text: the whole row is a link, so nothing inside it may be one.
          <span title={station.tagline}>{station.tagline}</span>
        )}
      </>
    ) : undefined;
  return (
    <ListRow
      href={`/brigade/${encodeURIComponent(station.name)}`}
      renderLink={routerLink}
      leading={<StationAvatar station={station.role} agent={station.name} />}
      title={name}
      description={description}
      trailing={
        <>
          <Meta label="Provider" value={station.provider} width={PROVIDER} />
          <Meta label="Runtime" value={station.runtime} width={RUNTIME} />
        </>
      }
      chevron
    />
  );
}
