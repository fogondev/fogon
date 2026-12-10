import { type HTMLAttributes, type ReactNode, type Ref, useId, useState } from "react";
import { PageTitle, SectionHeading } from "./headings.tsx";
import { cn } from "./lib/cn.ts";

/** How wide a page's content runs: the content width, the reading measure, or the whole pane. */
export type PageWidth = "content" | "reading" | "full";

const MAX_WIDTH: Record<PageWidth, string> = {
  content: "max-w-(--fogon-page-max)",
  reading: "max-w-(--fogon-page-max-reading)",
  full: "max-w-none",
};

/** Props of {@link Page}. */
export interface PageProps extends HTMLAttributes<HTMLElement> {
  /** The content's maximum width (default `content`, 1120 px; `reading` is 760 px for threads and details). */
  width?: PageWidth;
  /** The page's header, usually a {@link PageHeader}. It scrolls with the page unless it is `sticky`. */
  header?: ReactNode;
  /**
   * The column runs the pane's full height and the content after the header takes the rest, with no bottom
   * padding: a page empty state centers in the window, and a thread can reach the footer.
   */
  fill?: boolean;
  /**
   * Pinned under the scrolling body, aligned to the page column: the chat's composer, the pass's decision bar.
   * The body scrolls above it; a page with a footer fills the pane.
   */
  footer?: ReactNode;
  /** The footer's top edge: a `border` (default, an action bar) or a `fade` the content scrolls under (a composer). */
  footerEdge?: "border" | "fade";
  /** `main` (default) for a screen; `div` only to preview a page inside another one (the gallery). */
  as?: "main" | "div";
  ref?: Ref<HTMLElement>;
}

const FOOTER_EDGE = {
  border: "border-t border-surface-border py-3",
  // The content fades out over the last 24 px above the footer instead of being cut by a line.
  fade: "pb-(--fogon-page-gutter) before:pointer-events-none before:absolute before:inset-x-0 before:-top-6 before:h-6 before:bg-linear-to-t before:from-surface-background before:to-transparent",
} as const;

/**
 * A screen's one page edge: the `main` landmark, a scrolling body, the gutter (16/24/32 px by window width) and
 * the maximum width. Every screen is a `Page`; none sets its own padding or width.
 */
export function Page({
  width = "content",
  header,
  fill = false,
  footer,
  footerEdge = "border",
  as: Root = "main",
  className,
  children,
  ref,
  ...props
}: PageProps) {
  const [scrolled, setScrolled] = useState(false);
  const filled = fill || footer !== undefined;
  return (
    <Root
      ref={ref as Ref<HTMLDivElement>}
      className={cn("group/page flex h-full min-h-0 min-w-0 flex-1 flex-col", className)}
      data-page-width={width}
      data-scrolled={scrolled ? "true" : "false"}
      {...props}
    >
      <div
        data-page-body
        className="min-h-0 flex-1 overflow-y-auto"
        onScroll={(event) => setScrolled(event.currentTarget.scrollTop > 0)}
      >
        <div
          data-page-column
          className={cn(
            "mx-auto flex w-full min-w-0 flex-col px-(--fogon-page-gutter)",
            filled ? "min-h-full" : "pb-12",
            MAX_WIDTH[width],
          )}
        >
          {header}
          <div
            className={cn(
              "flex min-w-0 flex-col gap-8",
              header === undefined && "pt-6",
              filled && "flex-1",
            )}
          >
            {children}
          </div>
        </div>
      </div>
      {footer === undefined ? null : (
        <div
          data-page-footer
          data-edge={footerEdge}
          className={cn(
            "relative z-(--fogon-z-sticky) shrink-0 bg-surface-background",
            FOOTER_EDGE[footerEdge],
          )}
        >
          <div
            className={cn(
              "mx-auto flex w-full min-w-0 flex-col gap-2 px-(--fogon-page-gutter)",
              MAX_WIDTH[width],
            )}
          >
            {footer}
          </div>
        </div>
      )}
    </Root>
  );
}

/** Props of {@link PageHeader}. */
export interface PageHeaderProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /** The page's one title (an `h1`). */
  title: ReactNode;
  /** One or two lines under the title: what this page is about, or its state. */
  description?: ReactNode;
  /** The way back, usually a {@link Breadcrumb}; it sits above the title. */
  breadcrumb?: ReactNode;
  /** Before the title, a fixed-size avatar or icon. */
  leading?: ReactNode;
  /** The page's actions, right of the title; one of them at most is primary. */
  actions?: ReactNode;
  /** A header-tabs row (`<TabsList variant="header">`) under the title. */
  tabs?: ReactNode;
  /** Stay at the top of the page while its body scrolls, with an edge once something scrolls under it. */
  sticky?: boolean;
  ref?: Ref<HTMLElement>;
}

/** The header of a page: breadcrumb, title, description, actions and tabs, aligned to the page edge. */
export function PageHeader({
  title,
  description,
  breadcrumb,
  leading,
  actions,
  tabs,
  sticky = false,
  className,
  ...props
}: PageHeaderProps) {
  return (
    <header
      className={cn(
        "flex min-w-0 flex-col gap-2 pt-6",
        // Below the header: the tabs' own border, or the header's padding; a sticky header keeps its edge in view.
        tabs !== undefined ? "mb-6" : sticky ? "mb-6 pb-4" : "pb-6",
        sticky &&
          "sticky top-0 z-(--fogon-z-sticky) -mx-(--fogon-page-gutter) bg-surface-background px-(--fogon-page-gutter)",
        sticky &&
          tabs === undefined &&
          "border-b border-transparent transition-colors group-data-[scrolled=true]/page:border-surface-border",
        className,
      )}
      {...props}
    >
      {breadcrumb}
      <div className="flex min-h-(--fogon-control-height-lg) flex-wrap items-center gap-x-4 gap-y-3">
        <div className="flex min-w-[min(100%,16rem)] flex-1 items-center gap-3">
          {leading !== undefined && <div className="flex shrink-0 items-center">{leading}</div>}
          <div className="min-w-0">
            <PageTitle className="truncate">{title}</PageTitle>
            {description !== undefined && (
              <p className="mt-0.5 line-clamp-2 text-body-sm text-ink-muted">{description}</p>
            )}
          </div>
        </div>
        {actions !== undefined && (
          <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>
        )}
      </div>
      {tabs !== undefined && <div className="mt-2">{tabs}</div>}
    </header>
  );
}

/** Props of {@link Section}. */
export interface SectionProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /** The section's heading (an `h2`). */
  title: ReactNode;
  /** How many items the section holds, shown muted beside the title. */
  count?: number;
  /** One line under the heading. */
  description?: ReactNode;
  /** The section's own actions or controls (a period picker, a "See all"), right of the heading. */
  actions?: ReactNode;
  ref?: Ref<HTMLElement>;
}

/** A titled part of a page: heading, count, description and actions, then the content, spaced the same everywhere. */
export function Section({
  title,
  count,
  description,
  actions,
  className,
  children,
  ...props
}: SectionProps) {
  const headingId = useId();
  return (
    <section
      aria-labelledby={headingId}
      className={cn("flex min-w-0 flex-col gap-3", className)}
      {...props}
    >
      <div className="flex min-h-(--fogon-control-height-default) flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div className="min-w-0">
          <SectionHeading id={headingId} className="flex items-baseline gap-2">
            {title}
            {count !== undefined && (
              <span className="text-body-sm font-normal text-ink-faint tabular-nums">{count}</span>
            )}
          </SectionHeading>
          {description !== undefined && (
            <p className="mt-0.5 text-body-sm text-ink-muted">{description}</p>
          )}
        </div>
        {actions !== undefined && (
          <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>
        )}
      </div>
      {children}
    </section>
  );
}

/** Props of {@link Toolbar}. */
export interface ToolbarProps extends HTMLAttributes<HTMLDivElement> {
  /** The group's accessible name ("Filters", "Run filters"). */
  label: string;
  /** Actions on the right (export, a primary "New"), kept apart from the filters. */
  actions?: ReactNode;
  ref?: Ref<HTMLDivElement>;
}

/**
 * One row of filters (the children, left) and actions (right). It wraps onto a second row when the window is
 * narrow instead of squeezing its controls; the filters keep their own widths.
 */
export function Toolbar({ label, actions, className, children, ...props }: ToolbarProps) {
  return (
    // A fieldset would bring a border, padding and `min-width: min-content`, which breaks the wrapping.
    // biome-ignore lint/a11y/useSemanticElements: a group of filters, not a form section.
    <div
      role="group"
      aria-label={label}
      className={cn("flex min-w-0 flex-wrap items-start gap-x-3 gap-y-2", className)}
      {...props}
    >
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">{children}</div>
      {actions !== undefined && (
        <div data-toolbar-actions className="ml-auto flex shrink-0 items-center gap-2">
          {actions}
        </div>
      )}
    </div>
  );
}
