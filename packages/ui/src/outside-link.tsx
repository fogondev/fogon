import { ExternalLink } from "lucide-react";
import { cn } from "./lib/cn.ts";
import { safeHttpsUrl } from "./lib/url.ts";

/** Props of {@link OutsideLink}. */
export interface OutsideLinkProps {
  /** Where it goes; only a plain `https:` address becomes a link, anything else draws nothing. */
  href: string;
  /** What it says ("Open on GitHub"); the destination host is added to the accessible name. */
  children: string;
  /**
   * Opens the address outside the app (the system browser in the shell). The app wires its opener here, so a link
   * never navigates the app's own window.
   */
  onOpen: (href: string) => void;
  className?: string;
}

/**
 * A quiet link that leaves the app ("Open on GitHub"): ink, underlined on hover, with the outside-arrow icon, never
 * the primary color. Its host is in the accessible name.
 */
export function OutsideLink({ href, children, onOpen, className }: OutsideLinkProps) {
  const url = safeHttpsUrl(href);
  if (url === null) {
    return null;
  }
  return (
    <a
      href={url.href}
      rel="noopener noreferrer"
      aria-label={`${children} (${url.host})`}
      className={cn(
        "inline-flex shrink-0 items-center gap-1 rounded-control text-body-sm text-ink-muted underline-offset-4 transition-colors hover:text-ink-foreground hover:underline",
        className,
      )}
      onClick={(event) => {
        event.preventDefault();
        onOpen(url.href);
      }}
    >
      {children}
      <ExternalLink aria-hidden size={14} strokeWidth={1.75} />
    </a>
  );
}
