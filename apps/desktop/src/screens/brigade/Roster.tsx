import {
  InlineCode,
  List,
  ListRow,
  StationAvatar,
  StatusPill,
  stationCharacterState,
  stationStateLabel,
  stationStatus,
} from "@fogon/ui";
import { stationRole } from "@fogon/ui-tokens/roles";
import { routerLink } from "../../app/links.tsx";
import {
  countIn,
  displayName,
  roleLine,
  type Station,
  type StationState,
  stationHref,
  type Tab,
} from "./shared.tsx";

/**
 * The picked row's edge in its station's colour, as in Andrew's roster (the raised fill comes with `selected`).
 * Static class names, so Tailwind finds them.
 */
const PICKED_EDGE: Readonly<Record<ReturnType<typeof stationRole>, string>> = {
  "chief-of-staff": "ring-1 ring-inset ring-role-chief-of-staff/45",
  developer: "ring-1 ring-inset ring-role-developer/45",
  qa: "ring-1 ring-inset ring-role-qa/45",
  "ci-gate": "ring-1 ring-inset ring-role-ci-gate/45",
  architect: "ring-1 ring-inset ring-role-architect/45",
  devops: "ring-1 ring-inset ring-role-devops/45",
  ciso: "ring-1 ring-inset ring-role-ciso/45",
  unknown: "ring-1 ring-inset ring-line-control",
};

/** The states worth a dot on the avatar: the station is doing something, or waits on the human. */
function live(state: StationState | undefined): boolean {
  if (state === undefined) {
    return false;
  }
  const status = stationStatus(state);
  return status === "cooking" || status === "waiting";
}

/**
 * The roster: one row per station, its character (cooking ones flicker, waiting ones bob, idle ones doze), its name,
 * its role when the name does not say it, and its provider. Rows are links to the station's profile; the arrow
 * keys move between them (one tab stop). `selected` is the station whose profile is open.
 */
export function RosterList({
  stations,
  selected,
  states,
  tab,
  chevron = false,
}: {
  stations: readonly Station[];
  selected: string | undefined;
  states: ReadonlyMap<string, StationState>;
  tab: Tab | null;
  chevron?: boolean;
}) {
  return (
    <List label="Stations" className="gap-1">
      {stations.map((station) => {
        const state = states.get(station.name);
        const picked = station.name === selected;
        const line = [roleLine(station), station.provider].filter((part) => part !== null);
        return (
          <ListRow
            key={station.name}
            href={stationHref(station.name, tab)}
            renderLink={routerLink}
            selected={picked}
            className={picked ? PICKED_EDGE[stationRole(station.role, station.name)] : undefined}
            leading={
              <StationAvatar
                station={station.role}
                agent={station.name}
                size="xl"
                state={state === undefined ? undefined : stationCharacterState(state)}
                status={live(state) && state !== undefined ? stationStatus(state) : undefined}
              />
            }
            title={<span className="font-semibold">{displayName(station)}</span>}
            description={
              <>
                {live(state) && state !== undefined && (
                  <span className="font-medium text-ink-foreground">{`${stationStateLabel(state)} · `}</span>
                )}
                {line.join(" · ")}
              </>
            }
            chevron={chevron}
          />
        );
      })}
    </List>
  );
}

/** "2 stations · from factory.yaml": what the roster holds and where it comes from. */
export function RosterSummary({ count }: { count: number }) {
  return (
    <InlineCode text={`${count} ${count === 1 ? "station" : "stations"} · from \`factory.yaml\``} />
  );
}

/** The brigade's live pill: how many stations cook, else how many wait on the human; nothing while all rest. */
export function RosterPill({
  stations,
  states,
}: {
  stations: readonly Station[];
  states: ReadonlyMap<string, StationState>;
}) {
  const cooking = countIn(stations, states, "cooking");
  if (cooking > 0) {
    return <StatusPill status="cooking">{`${cooking} cooking`}</StatusPill>;
  }
  const waiting = countIn(stations, states, "waiting");
  return waiting > 0 ? (
    <StatusPill status="waiting">{`${waiting} waiting on you`}</StatusPill>
  ) : null;
}
