import type { HTMLAttributes, ReactNode, Ref } from "react";
import { PageTitle } from "./headings.tsx";
import { cn } from "./lib/cn.ts";

/** Props of {@link MasterDetail}. */
export interface MasterDetailProps extends Omit<HTMLAttributes<HTMLElement>, "title"> {
  /** The screen's one title (an `h1`), over the list: "Brigade". */
  title: ReactNode;
  /** One line under the title: what the list holds ("4 stations · from factory.yaml"). */
  description?: ReactNode;
  /** The list's live state beside the title, a `StatusPill` from fogond's data. */
  status?: ReactNode;
  /** The accessible name of the list's navigation ("Stations"). */
  label: string;
  /** The list of things to pick, usually a `List` of link rows whose current one is the detail shown. */
  master: ReactNode;
  /** The picked thing: a `Page as="div"` whose header names it (a `ProfileHeader`). */
  children: ReactNode;
  ref?: Ref<HTMLElement>;
}

/**
 * A list beside the detail of its picked item, as a screen's `main` (the brigade's roster and a station's profile):
 * the list column (300 px, 320 px from 1600) with the screen's title and its own scroll, a hairline, then the
 * detail filling the rest. For windows of 1100 px and up; below that the screen shows the list as a page and the
 * detail as its own route.
 */
export function MasterDetail({
  title,
  description,
  status,
  label,
  master,
  children,
  className,
  ref,
  ...props
}: MasterDetailProps) {
  return (
    <main
      ref={ref as Ref<HTMLElement>}
      data-master-detail
      className={cn("flex h-full min-h-0 min-w-0 flex-1", className)}
      {...props}
    >
      <div
        data-master
        className="flex w-75 shrink-0 flex-col border-r border-line-divider ultra:w-80"
      >
        {/* As tall as the page bars, so the title sits on the sidebar brand row's line. */}
        <header className="flex min-h-(--fogon-header-height) shrink-0 flex-col justify-center gap-0.5 px-5 pt-4 pb-3">
          <div className="flex min-h-(--fogon-control-height-lg) min-w-0 items-center gap-3">
            <PageTitle className="min-w-0 truncate">{title}</PageTitle>
            {status}
          </div>
          {description !== undefined && (
            <p className="line-clamp-2 text-body-sm text-ink-muted">{description}</p>
          )}
        </header>
        <nav
          aria-label={label}
          data-master-body
          className="min-h-0 flex-1 overflow-y-auto px-3 pb-6"
        >
          {master}
        </nav>
      </div>
      <div data-detail className="flex min-h-0 min-w-0 flex-1 flex-col">
        {children}
      </div>
    </main>
  );
}
