import { type HTMLAttributes, type ReactNode, type Ref, useId, useState } from "react";
import { PageTitle, SectionHeading } from "./headings.tsx";
import { cn } from "./lib/cn.ts";

/**
 * How wide a page's content runs: `content` fills the window up to 2240 px (a 32" ultrawide fills; a 5K window
 * stops there, start-aligned), its grids adding columns as it grows; `reading` for what is read top to bottom
 * (760 px); `focus` for a page about one thing (the pass, a station): 1440 px, centred in the pane, with its aside
 * beside it as one frame; `full` for a screen with no maximum at all (a board that scrolls sideways).
 */
export type PageWidth = "content" | "reading" | "focus" | "full";

/** Where a reading page's column sits: on the content column's left edge (`start`), or centered in the pane. */
export type PageAlign = "start" | "center";

/** The window width from which a page's aside sits beside the body: `rail` (1100 px) or `ultra` (1600 px). */
export type PageAsideFrom = "rail" | "ultra";

/** What the aside does below that width: `stack` under the content (one scroll), or `hidden`. */
export type PageAsideBelow = "stack" | "before" | "hidden";

const MAX_WIDTH = {
  content: "max-w-(--fogon-page-max)",
  reading: "max-w-(--fogon-page-max-reading)",
  focus: "max-w-(--fogon-page-max-focus) mx-auto",
  full: "max-w-none",
} as const;

// The reading measure inside the content column: the same text width as a centered reading column (760 px with its
// gutters), but starting on the content column's edge, so a detail keeps its list's left edge.
const READING_MEASURE = "max-w-[calc(var(--fogon-page-max-reading)_-_2*var(--fogon-page-gutter))]";

/** The column's and the measure's widths for a page's width and alignment. */
function pageWidths(width: PageWidth, align: PageAlign): { column: string; measure?: string } {
  if (width === "reading") {
    return align === "start"
      ? { column: MAX_WIDTH.content, measure: READING_MEASURE }
      : { column: `${MAX_WIDTH.reading} mx-auto` };
  }
  return { column: MAX_WIDTH[width] };
}

/**
 * The bar's inset (`--fogon-page-inset`, read by `PageHeader` and `ProfileHeader`): the gutter, or on a framed page
 * (focus, or a centred reading column) the margin around its frame plus the gutter, so the bar's first word sits
 * over the content's left edge. The percentage resolves on the bar, against the pane's width.
 */
const INSET = {
  gutter: "[--fogon-page-inset:var(--fogon-page-gutter)]",
  frame:
    "[--fogon-page-inset:max(var(--fogon-page-gutter),calc((100%_-_var(--fogon-page-frame))/2_+_var(--fogon-page-gutter)))]",
} as const;

/** A framed page's measure: `focus` (a page about one thing) or `reading` (a centred thread). */
type FrameMeasure = "focus" | "reading";

/**
 * A framed page's frame (`--fogon-page-frame`): its measure, plus the aside and a gutter from the width where the
 * aside stands beside the content. Written out per measure and breakpoint so Tailwind sees them.
 */
const FRAME = {
  focus: {
    alone: "[--fogon-page-frame:var(--fogon-page-max-focus)]",
    rail: "[--fogon-page-frame:var(--fogon-page-max-focus)] rail:[--fogon-page-frame:calc(var(--fogon-page-max-focus)+var(--fogon-aside-width)+var(--fogon-page-gutter))] ultra:[--fogon-page-frame:calc(var(--fogon-page-max-focus)+var(--fogon-aside-width-wide)+var(--fogon-page-gutter))]",
    ultra:
      "[--fogon-page-frame:var(--fogon-page-max-focus)] ultra:[--fogon-page-frame:calc(var(--fogon-page-max-focus)+var(--fogon-aside-width-wide)+var(--fogon-page-gutter))]",
  },
  reading: {
    alone: "[--fogon-page-frame:var(--fogon-page-max-reading)]",
    rail: "[--fogon-page-frame:var(--fogon-page-max-reading)] rail:[--fogon-page-frame:calc(var(--fogon-page-max-reading)+var(--fogon-aside-width)+var(--fogon-page-gutter))] ultra:[--fogon-page-frame:calc(var(--fogon-page-max-reading)+var(--fogon-aside-width-wide)+var(--fogon-page-gutter))]",
    ultra:
      "[--fogon-page-frame:var(--fogon-page-max-reading)] ultra:[--fogon-page-frame:calc(var(--fogon-page-max-reading)+var(--fogon-aside-width-wide)+var(--fogon-page-gutter))]",
  },
} as const;

/**
 * A framed page's aside, composed with the content (the reference's pass): one scroll, the content column and the
 * aside side by side from the aside's breakpoint, the aside a column of cards held at the top while the content
 * scrolls, with no band or hairline of its own. Below the breakpoint it stacks after the content, before it, or
 * hides. The footer keeps to the content column: a spacer as wide as the aside stands beside it.
 */
const COMPOSED = {
  rail: {
    frame: "flex-col rail:flex-row",
    aside:
      "w-full px-(--fogon-page-gutter) rail:sticky rail:top-0 rail:self-start rail:w-(--fogon-aside-width) rail:shrink-0 rail:pt-6 rail:pb-12 rail:pl-0 ultra:w-(--fogon-aside-width-wide)",
    stack: "flex pb-12",
    before: "flex pt-6 rail:order-last",
    hidden: "hidden rail:flex",
    spacer:
      "hidden shrink-0 rail:block rail:w-(--fogon-aside-width) ultra:w-(--fogon-aside-width-wide)",
  },
  ultra: {
    frame: "flex-col ultra:flex-row",
    aside:
      "w-full px-(--fogon-page-gutter) ultra:sticky ultra:top-0 ultra:self-start ultra:w-(--fogon-aside-width-wide) ultra:shrink-0 ultra:pt-6 ultra:pb-12 ultra:pl-0",
    stack: "flex pb-12",
    before: "flex pt-6 ultra:order-last",
    hidden: "hidden ultra:flex",
    spacer: "hidden shrink-0 ultra:block ultra:w-(--fogon-aside-width-wide)",
  },
} as const;

/**
 * The classes that switch a page with an aside between its two layouts, written out per breakpoint so Tailwind sees
 * them. Beside: the body and the aside scroll on their own. Stacked: the page itself scrolls, the bar and the footer
 * stick, and the aside follows the content.
 */
const ASIDE_LAYOUT = {
  rail: {
    root: "overflow-y-auto rail:overflow-visible",
    split: "flex-col rail:flex-row",
    main: "flex-none rail:min-h-0 rail:flex-1",
    body: "overflow-visible rail:overflow-y-auto",
    stack:
      "w-full border-t rail:w-(--fogon-aside-width) rail:border-t-0 rail:border-l rail:overflow-y-auto",
    before:
      "w-full border-b rail:order-last rail:w-(--fogon-aside-width) rail:border-b-0 rail:border-l rail:overflow-y-auto",
    hidden: "hidden rail:flex rail:w-(--fogon-aside-width) rail:border-l rail:overflow-y-auto",
  },
  ultra: {
    root: "overflow-y-auto ultra:overflow-visible",
    split: "flex-col ultra:flex-row",
    main: "flex-none ultra:min-h-0 ultra:flex-1",
    body: "overflow-visible ultra:overflow-y-auto",
    stack:
      "w-full border-t ultra:w-(--fogon-aside-width) ultra:border-t-0 ultra:border-l ultra:overflow-y-auto",
    before:
      "w-full border-b ultra:order-last ultra:w-(--fogon-aside-width) ultra:border-b-0 ultra:border-l ultra:overflow-y-auto",
    hidden: "hidden ultra:flex ultra:w-(--fogon-aside-width) ultra:border-l ultra:overflow-y-auto",
  },
} as const;

/** Props of {@link Page}. */
export interface PageProps extends HTMLAttributes<HTMLElement> {
  /**
   * The content's maximum width: `content` (default: fills up to 2240 px), `reading` (760 px,
   * threads and details), `focus` (1440 px centred, a page about one thing; its aside joins it as one frame) or
   * `full` (no maximum).
   */
  width?: PageWidth;
  /**
   * A `reading` page starts on the content column's edge by default, so every screen shares one left edge (a
   * detail does not jump right of its list). `center` centers the reading column in the pane: a chat thread.
   */
  align?: PageAlign;
  /** The page's top bar, a {@link PageHeader}: it stays at the top while the body scrolls under it. */
  header?: ReactNode;
  /**
   * The column runs the pane's full height and the content takes the rest, with no bottom padding: a page empty
   * state centers in the window, and a thread can reach the footer.
   */
  fill?: boolean;
  /**
   * Pinned under the scrolling body, aligned to the page column: the chat's composer, the pass's decision bar.
   * The body scrolls above it; a page with a footer fills the pane.
   */
  footer?: ReactNode;
  /** The footer's top edge: a hairline (`border`, default, an action bar) or a `fade` the content scrolls under. */
  footerEdge?: "border" | "fade";
  /**
   * The live or selected thing beside the body (the pass under the lamps, the station being watched): a panel on
   * the aside surface right of the body, under the bar, 360 px wide (400 px on an ultrawide window). On a `focus`
   * page it is a column of cards right beside the content instead, the two centred in the pane as one frame.
   */
  aside?: ReactNode;
  /** The aside's accessible name ("The pass", "Watching"); required with `aside`. */
  asideLabel?: string;
  /** From which window width the aside sits beside the body (default `rail`, 1100 px). */
  asideFrom?: PageAsideFrom;
  /**
   * Below that width, the aside is stacked under the content (`stack`, default), stacked before it (`before`: what
   * the human must act on comes first, the pass on Service; it is then first in reading order at every width) or
   * `hidden`.
   */
  asideBelow?: PageAsideBelow;
  /** `main` (default) for a screen; `div` only to preview a page inside another one (the gallery). */
  as?: "main" | "div";
  ref?: Ref<HTMLElement>;
}

const FOOTER_EDGE = {
  border: "border-t border-line-divider py-3",
  // The content fades out over the last 24 px above the footer instead of being cut by a line.
  fade: "pb-(--fogon-page-gutter) before:pointer-events-none before:absolute before:inset-x-0 before:-top-6 before:h-6 before:bg-linear-to-t before:from-surface-background before:to-transparent",
} as const;

/**
 * A screen's one page edge: the `main` landmark, the top bar, a scrolling body, the gutter (16/24/32 px by window
 * width), the maximum width and an optional aside. Every screen is a `Page`; none sets its own padding or width.
 */
export function Page({
  width = "content",
  align = "start",
  header,
  fill = false,
  footer,
  footerEdge = "border",
  aside,
  asideLabel,
  asideFrom = "rail",
  asideBelow = "stack",
  as: Root = "main",
  className,
  children,
  ref,
  ...props
}: PageProps) {
  const [scrolled, setScrolled] = useState(false);
  const filled = fill || footer !== undefined;
  const widths = pageWidths(width, align);
  const hasAside = aside !== undefined && aside !== null;
  const stacked = hasAside && asideBelow !== "hidden";
  const layout = ASIDE_LAYOUT[asideFrom];
  // A page about one thing, or a centred thread, is framed: its bar lines up with it, and its aside joins it.
  const measure: FrameMeasure | null =
    width === "focus" ? "focus" : width === "reading" && align === "center" ? "reading" : null;
  const frameVars =
    measure === null
      ? INSET.gutter
      : cn(hasAside ? FRAME[measure][asideFrom] : FRAME[measure].alone, INSET.frame);
  if (measure !== null && hasAside) {
    return (
      <ComposedPage
        as={Root}
        width={width}
        ref={ref}
        header={header}
        filled={filled}
        footer={footer}
        footerEdge={footerEdge}
        aside={aside}
        asideLabel={asideLabel}
        asideFrom={asideFrom}
        asideBelow={asideBelow}
        className={cn(frameVars, className)}
        {...props}
      >
        {children}
      </ComposedPage>
    );
  }
  const asideElement = hasAside ? (
    <aside
      data-page-aside
      aria-label={asideLabel}
      className={cn(
        "flex shrink-0 flex-col gap-6 border-line-divider bg-surface-aside px-(--fogon-page-gutter) py-6 ultra:w-(--fogon-aside-width-wide)",
        layout[asideBelow],
      )}
    >
      {aside}
    </aside>
  ) : null;
  return (
    <Root
      ref={ref as Ref<HTMLDivElement>}
      className={cn(
        "group/page flex h-full min-h-0 min-w-0 flex-1 flex-col",
        stacked && layout.root,
        frameVars,
        className,
      )}
      data-page-width={width}
      data-page-align={align}
      data-scrolled={scrolled ? "true" : "false"}
      {...(hasAside ? { "data-aside-from": asideFrom, "data-aside-below": asideBelow } : {})}
      {...props}
    >
      {header}
      <div
        data-page-split
        className={cn("flex min-h-0 min-w-0 flex-1", stacked ? layout.split : "flex-row")}
      >
        {hasAside && asideBelow === "before" ? asideElement : null}
        <div
          data-page-main
          className={cn("flex min-w-0 flex-col", stacked ? layout.main : "min-h-0 flex-1")}
        >
          <div
            data-page-body
            className={cn("min-h-0 flex-1", stacked ? layout.body : "overflow-y-auto")}
            onScroll={(event) => setScrolled(event.currentTarget.scrollTop > 0)}
          >
            <div
              data-page-column
              className={cn(
                "flex w-full min-w-0 flex-col px-(--fogon-page-gutter) pt-6",
                filled ? "min-h-full" : "pb-12",
                widths.column,
              )}
            >
              <div
                data-page-measure
                className={cn("flex w-full min-w-0 flex-col", widths.measure, filled && "flex-1")}
              >
                <div className={cn("flex min-w-0 flex-col gap-8", filled && "flex-1")}>
                  {children}
                </div>
              </div>
            </div>
          </div>
          {footer === undefined ? null : (
            <div
              data-page-footer
              data-edge={footerEdge}
              className={cn(
                "relative z-(--fogon-z-sticky) shrink-0 bg-surface-background",
                stacked && "sticky bottom-0",
                FOOTER_EDGE[footerEdge],
              )}
            >
              <div className={cn("w-full min-w-0 px-(--fogon-page-gutter)", widths.column)}>
                <div className={cn("flex w-full min-w-0 flex-col gap-2", widths.measure)}>
                  {footer}
                </div>
              </div>
            </div>
          )}
        </div>
        {hasAside && asideBelow !== "before" ? asideElement : null}
      </div>
    </Root>
  );
}

/** Props of {@link ComposedPage}: what `Page` hands over for a framed page with an aside. */
interface ComposedPageProps extends HTMLAttributes<HTMLElement> {
  as: "main" | "div";
  width: PageWidth;
  header: ReactNode;
  filled: boolean;
  footer: ReactNode;
  footerEdge: "border" | "fade";
  aside: ReactNode;
  asideLabel: string | undefined;
  asideFrom: PageAsideFrom;
  asideBelow: PageAsideBelow;
  ref?: Ref<HTMLElement>;
}

/**
 * A framed page with its aside (`Page width="focus" aside`, or a centred reading column with one): one scrolling
 * body holding one frame, centred in the pane, of the content column and the aside beside it. The bar's inset lines
 * up with the frame; the footer keeps to the content column.
 */
function ComposedPage({
  as: Root,
  width,
  header,
  filled,
  footer,
  footerEdge,
  aside,
  asideLabel,
  asideFrom,
  asideBelow,
  className,
  children,
  ref,
  ...props
}: ComposedPageProps) {
  const [scrolled, setScrolled] = useState(false);
  const composed = COMPOSED[asideFrom];
  const asideElement = (
    <aside
      data-page-aside
      aria-label={asideLabel}
      className={cn("flex-col gap-6", composed.aside, composed[asideBelow])}
    >
      {aside}
    </aside>
  );
  return (
    <Root
      ref={ref as Ref<HTMLDivElement>}
      className={cn("group/page flex h-full min-h-0 min-w-0 flex-1 flex-col", className)}
      data-page-width={width}
      data-page-align="center"
      data-scrolled={scrolled ? "true" : "false"}
      data-aside-from={asideFrom}
      data-aside-below={asideBelow}
      {...props}
    >
      {header}
      <div data-page-split className="flex min-h-0 min-w-0 flex-1 flex-row">
        <div data-page-main className="flex min-h-0 min-w-0 flex-1 flex-col">
          <div
            data-page-body
            className="min-h-0 flex-1 overflow-y-auto"
            onScroll={(event) => setScrolled(event.currentTarget.scrollTop > 0)}
          >
            <div
              data-page-frame
              className={cn(
                "mx-auto flex w-full max-w-(--fogon-page-frame) min-w-0",
                composed.frame,
                filled && "min-h-full",
              )}
            >
              {asideBelow === "before" ? asideElement : null}
              <div
                data-page-column
                className={cn(
                  "flex w-full min-w-0 flex-1 flex-col px-(--fogon-page-gutter) pt-6",
                  filled ? "min-h-full" : "pb-12",
                )}
              >
                <div data-page-measure className="flex w-full min-w-0 flex-1 flex-col">
                  <div className="flex min-w-0 flex-1 flex-col gap-8">{children}</div>
                </div>
              </div>
              {asideBelow === "before" ? null : asideElement}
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
              <div className="mx-auto flex w-full max-w-(--fogon-page-frame) min-w-0">
                <div className="flex w-full min-w-0 flex-1 flex-col gap-2 px-(--fogon-page-gutter)">
                  {footer}
                </div>
                <div aria-hidden data-page-footer-aside className={composed.spacer} />
              </div>
            </div>
          )}
        </div>
      </div>
    </Root>
  );
}

/** Props of {@link PageHeader}. */
export interface PageHeaderProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /**
   * The page's one title (an `h1`). Leave it out only when the page's body opens with its own hero heading (the
   * pass's issue at 34 px): the bar then holds the breadcrumb and the status on one line, and never repeats it.
   */
  title?: ReactNode;
  /** One line under the title: what this page is about. The bar grows to hold it. */
  description?: ReactNode;
  /** The way back, usually a {@link Breadcrumb}; it sits above the title. */
  breadcrumb?: ReactNode;
  /** Before the title, a fixed-size avatar or icon. */
  leading?: ReactNode;
  /**
   * The page's live state, right after the title: a {@link StatusPill} the screen fills with real data ("Kitchen is
   * hot · 4 burners on"). Leave it out when the page has no live state.
   */
  status?: ReactNode;
  /** The page's actions, at the bar's right end; one of them at most is primary. */
  actions?: ReactNode;
  /** A header-tabs row (`<TabsList variant="header">`) in the bar's bottom edge. */
  tabs?: ReactNode;
  ref?: Ref<HTMLElement>;
}

/**
 * The page's top bar (`Page`'s `header`): 64 px tall across the main area, a hairline under it. Breadcrumb above the
 * title, the title (22 px), its live status, the actions on the right, tabs in the bottom edge.
 */
export function PageHeader({
  title,
  description,
  breadcrumb,
  leading,
  status,
  actions,
  tabs,
  className,
  ...props
}: PageHeaderProps) {
  return (
    <header
      data-page-header
      className={cn(
        "sticky top-0 z-(--fogon-z-sticky) flex min-h-(--fogon-header-height) shrink-0 flex-col justify-center gap-1 border-b border-line-divider bg-surface-background px-[var(--fogon-page-inset,var(--fogon-page-gutter))]",
        tabs === undefined ? "py-3" : "pt-3",
        className,
      )}
      {...props}
    >
      {title === undefined ? null : breadcrumb}
      {/* The title has a line of its own, as tall as the actions, and the actions sit on it: the title is at the
          same place on every screen, with or without a description under it or actions beside it. */}
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="flex min-w-[min(100%,16rem)] flex-1 items-center gap-3">
          {leading !== undefined && <div className="flex shrink-0 items-center">{leading}</div>}
          <div className="min-w-0 flex-1">
            <div className="flex min-h-(--fogon-control-height-lg) min-w-0 items-center gap-3">
              {title === undefined ? (
                // No title here: the page's hero has it. The way back takes the title's line.
                breadcrumb
              ) : (
                <PageTitle className="min-w-0 truncate">{title}</PageTitle>
              )}
              {status}
            </div>
            {description !== undefined && (
              <p className="line-clamp-2 text-body-sm text-ink-muted">{description}</p>
            )}
          </div>
        </div>
        {actions !== undefined && (
          <div className="flex min-h-(--fogon-control-height-lg) shrink-0 flex-wrap items-center gap-2">
            {actions}
          </div>
        )}
      </div>
      {tabs !== undefined && <div className="-mb-px">{tabs}</div>}
    </header>
  );
}

/** Props of {@link Section}. */
export interface SectionProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /** The section's heading (an `h2`), drawn as the reference's kicker: mono caps, tracked, faint. */
  title: ReactNode;
  /** How many items the section holds, after a dot ("THE RAIL · 4"). */
  count?: number;
  /** One line under the heading. */
  description?: ReactNode;
  /** The section's own actions or controls (a period picker, a "See all"), right of the heading. */
  actions?: ReactNode;
  ref?: Ref<HTMLElement>;
}

/**
 * A titled part of a page: the kicker heading and its count, a description, actions, then the content, spaced the
 * same everywhere.
 */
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
      <div
        className={cn(
          "flex flex-wrap items-center justify-between gap-x-4 gap-y-2",
          actions !== undefined && "min-h-(--fogon-control-height-sm)",
        )}
      >
        <div className="min-w-0">
          <SectionHeading id={headingId} className="flex items-baseline gap-2">
            {title}
            {count !== undefined && (
              <>
                <span aria-hidden>·</span>
                <span className="tabular-nums">{count}</span>
              </>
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
