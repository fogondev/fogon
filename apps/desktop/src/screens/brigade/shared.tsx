import { type RenderLink, stationName } from "@fogon/ui";
import { Link } from "react-router";

/** Draws the shared components' links (rows, breadcrumb) with the router. */
export const routerLink: RenderLink = ({ href, ...props }) => <Link to={href} {...props} />;

/** The station's name as people say it: its display name, else its slug in words. */
export function displayName(station: { name: string; display_name: string | null }): string {
  return station.display_name ?? stationName(station.name);
}
