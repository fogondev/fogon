import type { RenderLink } from "@fogon/ui";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Link } from "react-router";

/**
 * Draws the shared components' links (rows, tables, breadcrumbs, issue references) with the app's router: pass it
 * as `renderLink`. `@fogon/ui` does not know the router; this is the one adapter.
 */
export const routerLink: RenderLink = ({ href, className, children, ...rest }) => (
  <Link to={href} className={className} {...rest}>
    {children}
  </Link>
);

/**
 * Opens an address outside the app: the system browser in the shell, a new tab in a plain browser. Pass it as
 * `OutsideLink`'s `onOpen`.
 */
export async function openOutside(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}
