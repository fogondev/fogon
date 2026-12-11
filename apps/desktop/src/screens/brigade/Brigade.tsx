import { Ember } from "@fogon/brand";
import {
  Button,
  Card,
  EmptyState,
  InlineCode,
  ListSkeleton,
  MasterDetail,
  Page,
  PageHeader,
  Skeleton,
} from "@fogon/ui";
import { Link, useParams, useSearchParams } from "react-router";
import { useKitchenClosed } from "../../app/connection.tsx";
import { FogondErrorNotice } from "../../app/errors.tsx";
import { useNarrowWindow } from "../../app/sidebar-layout.ts";
import { BRIGADE_ERRORS } from "./errors.tsx";
import { Profile } from "./Profile.tsx";
import { RosterList, RosterPill, RosterSummary } from "./Roster.tsx";
import {
  type Station,
  type StationState,
  TABS,
  type Tab,
  tabOf,
  useBrigade,
  useStationStates,
} from "./shared.tsx";

/**
 * The brigade (read-only): the roster of stations beside the profile of the picked one, as Andrew's BrigadeConfig.
 * The pick is the route (`/brigade/:agent`, the open tab in `?tab=`), so it deep-links and the back button works;
 * `/brigade` shows the first station. Below 1100 px the roster is the page and a station opens its own.
 */
export function Brigade() {
  const { agent } = useParams();
  const [params] = useSearchParams();
  const tab = tabOf(params.get("tab"));
  const narrow = useNarrowWindow();
  const closed = useKitchenClosed();
  const list = useBrigade();
  const states = useStationStates();
  const stations = list.data?.stations;

  if (closed !== null) {
    return <ClosedKitchen reason={closed} />;
  }
  if (narrow && agent !== undefined) {
    return (
      <Profile
        agent={agent}
        station={stations?.find((s) => s.name === agent)}
        state={states.get(agent)}
        standalone
      />
    );
  }
  if (narrow || list.isError || stations?.length === 0) {
    return (
      <RosterPage
        stations={stations}
        states={states}
        tab={tab}
        error={list.isError ? list.error : null}
        onRetry={() => void list.refetch()}
      />
    );
  }

  const selected = agent ?? stations?.[0]?.name;
  return (
    <MasterDetail
      title="Brigade"
      description={stations === undefined ? undefined : <RosterSummary count={stations.length} />}
      status={
        stations === undefined ? undefined : <RosterPill stations={stations} states={states} />
      }
      label="Roster"
      master={
        stations === undefined ? (
          <ListSkeleton label="Loading the stations" rows={4} twoLine leading />
        ) : (
          <RosterList stations={stations} selected={selected} states={states} tab={tab} />
        )
      }
    >
      {selected === undefined ? (
        <ProfileLoading />
      ) : (
        <Profile
          key={selected}
          agent={selected}
          station={stations?.find((s) => s.name === selected)}
          state={states.get(selected)}
          standalone={false}
        />
      )}
    </MasterDetail>
  );
}

/** The roster as a page of its own: a narrow window, a failed read, or an empty brigade. */
function RosterPage({
  stations,
  states,
  tab,
  error,
  onRetry,
}: {
  stations: readonly Station[] | undefined;
  states: ReadonlyMap<string, StationState>;
  tab: Tab | null;
  error: unknown;
  onRetry: () => void;
}) {
  const empty = stations?.length === 0;
  return (
    <Page
      fill={empty}
      header={
        <PageHeader
          title="Brigade"
          status={
            stations === undefined ? undefined : <RosterPill stations={stations} states={states} />
          }
          description={
            stations === undefined || empty ? undefined : <RosterSummary count={stations.length} />
          }
        />
      }
    >
      {error !== null ? (
        <FogondErrorNotice error={error} onRetry={onRetry} words={BRIGADE_ERRORS} />
      ) : empty ? (
        <EmptyState
          variant="page"
          media={<Ember state="idle" size={96} label="" />}
          title="No stations yet"
          description={<InlineCode text="The factory has no agents; add them in `factory.yaml`." />}
        />
      ) : (
        <Card padding="list" variant="panel">
          {stations === undefined ? (
            <ListSkeleton label="Loading the stations" rows={4} twoLine leading />
          ) : (
            <RosterList
              stations={stations}
              selected={undefined}
              states={states}
              tab={tab}
              chevron
            />
          )}
        </Card>
      )}
    </Page>
  );
}

/** The detail while the roster loads: the header's shape (portrait, name, lede) over the body's. */
function ProfileLoading() {
  return (
    <div aria-busy="true" className="flex flex-col">
      <div className="flex items-center gap-5 px-(--fogon-page-gutter) pt-5 pb-4">
        <Skeleton className="size-26 rounded-[29px]" />
        <div className="flex flex-1 flex-col gap-2">
          <Skeleton className="h-6 w-48" />
          <Skeleton className="h-4 w-80 max-w-full" />
        </div>
      </div>
      <div className="flex h-11 items-center gap-6 border-b border-line-divider px-(--fogon-page-gutter)">
        {TABS.map((tab) => (
          <Skeleton key={tab} className="h-3 w-16" />
        ))}
      </div>
      <div className="flex flex-col gap-3 px-(--fogon-page-gutter) pt-6">
        <Skeleton className="h-4 w-2/5" />
        <Skeleton className="h-80 w-full" />
      </div>
    </div>
  );
}

/** fogond is not running (or not set up): the brigade shows up once the kitchen is open. */
function ClosedKitchen({ reason }: { reason: string }) {
  return (
    <Page fill header={<PageHeader title="Brigade" />}>
      <EmptyState
        variant="page"
        media={<Ember face="sleepy" size={96} label="" />}
        title="The kitchen is closed"
        description={`${reason}: the brigade shows up here once the kitchen is open.`}
        action={
          <Button asChild>
            <Link to="/welcome">How to open it</Link>
          </Button>
        }
      />
    </Page>
  );
}
