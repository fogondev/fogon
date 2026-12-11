import { stationName } from "@fogon/ui";

/** The station's name as people say it: its display name, else its slug in words. */
export function displayName(station: { name: string; display_name: string | null }): string {
  return station.display_name ?? stationName(station.name);
}
