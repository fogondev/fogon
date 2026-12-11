import { buildPath, type components, keys } from "@fogon/fogond-client";
import { stationName, stationStatus } from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { useKitchenState } from "../../app/KitchenEmber.tsx";

export type Station = components["schemas"]["Station"];
export type Detail = components["schemas"]["StationDetail"];
export type StationState = components["schemas"]["StationState"];

/** The station's name as people say it: its display name, else its slug in words. */
export function displayName(station: { name: string; display_name: string | null }): string {
  return station.display_name ?? stationName(station.name);
}

/** The station's role in words; the CI gate is found by its agent's name (fogond reports its role as devops). */
export function roleName(station: { name: string; role: string }): string {
  return stationName(station.name === "ci-gate" ? "ci-gate" : station.role);
}

/** The role, when the station's name does not already say it ("Dev" is a Developer; "QA" is QA). */
export function roleLine(station: Station): string | null {
  const role = roleName(station);
  return role === displayName(station) ? null : role;
}

/** The profile's tabs, in order, and the words on them. */
export const TABS = ["recipe", "permissions", "personality", "skills", "memory"] as const;
export type Tab = (typeof TABS)[number];
export const TAB_LABELS: Readonly<Record<Tab, string>> = {
  recipe: "Recipe",
  permissions: "Permissions",
  personality: "Personality",
  skills: "Skills",
  memory: "Memory",
};

/** The `?tab=` of the address, when it names a tab. */
export function tabOf(value: string | null): Tab | null {
  return TABS.find((tab) => tab === value) ?? null;
}

/** A station's profile route; it keeps the open tab, so picking another station compares the same view. */
export function stationHref(agent: string, tab: Tab | null): string {
  const path = `/brigade/${encodeURIComponent(agent)}`;
  return tab === null ? path : `${path}?tab=${tab}`;
}

/** The brigade from `GET /v1/brigade`, once the kitchen is open. */
export function useBrigade() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  return useQuery({
    queryKey: keys.brigade(),
    queryFn: () => client.get<{ stations: Station[] }>(buildPath(["brigade"])),
    enabled: ready,
  });
}

/**
 * Each station's live state by agent, from the kitchen's state the sidebar already reads (`GET /v1/kitchen/state`,
 * refreshed by `kitchen.changed`); empty while it is not there. The brigade endpoints carry no state.
 */
export function useStationStates(): ReadonlyMap<string, StationState> {
  const kitchen = useKitchenState();
  return new Map((kitchen.data?.stations ?? []).map((s) => [s.agent, s.state] as const));
}

/** How many of `stations` are in the vocabulary's `status` right now. */
export function countIn(
  stations: readonly Station[],
  states: ReadonlyMap<string, StationState>,
  status: "cooking" | "waiting",
): number {
  return stations.filter((s) => {
    const state = states.get(s.name);
    return state !== undefined && stationStatus(state) === status;
  }).length;
}
