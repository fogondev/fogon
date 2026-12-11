import type { ReactNode } from "react";
import { cn } from "./lib/cn.ts";
import { plainLink, type RenderLink } from "./lib/link.tsx";

/** Props of {@link IssueLink}. */
export interface IssueLinkProps {
  /** The issue's key (`FOGO-2`): its name in Fogón, so it is sans and muted, never mono. */
  issueKey: string;
  /** The issue's title; truncated to the space there is. */
  title?: ReactNode;
  /** Where the issue opens; without it, the reference is text. */
  href?: string;
  /** Draws the link with the app's router; a plain `<a>` by default. */
  renderLink?: RenderLink;
  /**
   * Let the title wrap onto a second line (then clamp) instead of truncating on one: a heading with room below it,
   * like a side panel's title.
   */
  wrap?: boolean;
  className?: string;
}

/**
 * A reference to an issue: the key, then the title, on one line that truncates. A quiet ink link (underline on
 * hover), never the primary color: it must not compete with the view's one primary action.
 */
export function IssueLink({
  issueKey,
  title,
  href,
  renderLink = plainLink,
  wrap = false,
  className,
}: IssueLinkProps) {
  const body = (
    <>
      <span
        className={cn(
          // Proportional figures, even in a tabular row or cell: tabular ones widen Inter's hyphen (`FOGO - 1`).
          "shrink-0 font-medium text-ink-muted normal-nums",
          // Without a title, the key is what underlines: a link must show it is one on hover.
          href !== undefined &&
            title === undefined &&
            "decoration-ink-faint underline-offset-4 group-hover/issue:underline",
        )}
      >
        {issueKey}
      </span>
      {title !== undefined && (
        <>
          {/* A flex container drops this space from the layout; the accessible name keeps it. */}{" "}
          <span
            className={cn(
              "min-w-0 text-ink-foreground underline-offset-4",
              !wrap && "truncate",
              href !== undefined && "group-hover/issue:underline",
            )}
          >
            {title}
          </span>
        </>
      )}
    </>
  );
  const classes = cn(
    "group/issue min-w-0 max-w-full",
    // Wrapped, the key and the title flow as one text of at most two lines; otherwise one line that truncates.
    wrap ? "line-clamp-2" : "inline-flex items-baseline gap-1.5",
    className,
  );
  if (href === undefined) {
    return <span className={classes}>{body}</span>;
  }
  return renderLink({
    href,
    className: cn(classes, "rounded-control transition-colors hover:text-ink-foreground"),
    children: body,
  });
}
