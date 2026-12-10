import { ChevronRight } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "./lib/cn.ts";

/** One step of a {@link Breadcrumb}: a label, and where it goes (none for the current page). */
export interface BreadcrumbItem {
  label: ReactNode;
  href?: string;
}

/** What {@link BreadcrumbProps.renderLink} receives: draw a link to `href` with this class and children. */
export interface BreadcrumbLinkProps {
  href: string;
  className: string;
  children: ReactNode;
}

/** Props of {@link Breadcrumb}. */
export interface BreadcrumbProps {
  items: readonly BreadcrumbItem[];
  /** Draws a link with the app's router (`<Link to={href}>`); a plain `<a>` by default. */
  renderLink?: (link: BreadcrumbLinkProps) => ReactNode;
  className?: string;
}

const LINK =
  "truncate rounded-control text-ink-muted underline-offset-4 transition-colors hover:text-ink-foreground hover:underline";

function plainLink({ href, className, children }: BreadcrumbLinkProps) {
  return (
    <a href={href} className={className}>
      {children}
    </a>
  );
}

/**
 * The way back from a detail page (`The line / Developer`). The last item without an `href` is the current page:
 * text marked `aria-current`, never a link to itself.
 */
export function Breadcrumb({ items, renderLink = plainLink, className }: BreadcrumbProps) {
  return (
    <nav aria-label="Breadcrumb" className={cn("min-w-0", className)}>
      <ol className="flex min-w-0 items-center gap-1 text-body-sm text-ink-faint">
        {items.map((item, index) => {
          const last = index === items.length - 1;
          return (
            // biome-ignore lint/suspicious/noArrayIndexKey: the trail is positional and never reorders.
            <li key={index} className="flex min-w-0 items-center gap-1">
              {index > 0 && (
                <ChevronRight aria-hidden size={14} strokeWidth={1.75} className="shrink-0" />
              )}
              {item.href !== undefined && !last ? (
                renderLink({ href: item.href, className: LINK, children: item.label })
              ) : (
                <span
                  aria-current={last ? "page" : undefined}
                  className={cn("truncate", last && "text-ink-muted")}
                >
                  {item.label}
                </span>
              )}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
