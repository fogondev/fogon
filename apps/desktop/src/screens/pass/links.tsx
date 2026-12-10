import type { LinkRenderProps } from "@fogon/ui";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLink } from "lucide-react";
import { Link } from "react-router";
import { safeHttpsUrl } from "../chat/SafeText.tsx";

/** Draws the shared components' links with the app's router. */
export function routerLink({ href, className, children, ...rest }: LinkRenderProps) {
  return (
    <Link to={href} className={className} {...rest}>
      {children}
    </Link>
  );
}

/** Opens an address outside the app: the system browser in the shell, a new tab in a plain browser. */
async function openOutside(url: string): Promise<void> {
  try {
    await openUrl(url);
  } catch {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

/**
 * A quiet link that leaves the app ("Open on GitHub"): ink, underlined on hover, with the outside-arrow icon, never
 * the primary color. Only an `https:` address becomes a link; its host is in the accessible name.
 */
export function OutsideLink({ href, children }: { href: string; children: string }) {
  const url = safeHttpsUrl(href);
  if (url === null) {
    return null;
  }
  return (
    <a
      href={url.href}
      rel="noopener noreferrer"
      aria-label={`${children} (${url.host})`}
      className="inline-flex shrink-0 items-center gap-1 rounded-control text-label text-ink-muted underline-offset-4 transition-colors hover:text-ink-foreground hover:underline"
      onClick={(event) => {
        event.preventDefault();
        void openOutside(url.href);
      }}
    >
      {children}
      <ExternalLink aria-hidden size={14} strokeWidth={1.75} />
    </a>
  );
}
