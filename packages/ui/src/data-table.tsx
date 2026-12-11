import { ArrowDown, ArrowUp } from "lucide-react";
import { type ReactNode, useState } from "react";
import { useChangeFlash } from "./change-flash.ts";
import { MISSING } from "./labels.ts";
import { cn } from "./lib/cn.ts";
import { plainLink, type RenderLink } from "./lib/link.tsx";
import { Skeleton } from "./surface.tsx";

/** A body row that takes the ember fill when its state changes (a hook needs a component per row). */
function ChangeRow({
  changeKey,
  className,
  children,
  "data-current": dataCurrent,
}: {
  changeKey: string | undefined;
  className: string;
  children: ReactNode;
  "data-current": "true" | undefined;
}) {
  const { className: flashClass, ...flash } = useChangeFlash(changeKey);
  return (
    <tr data-current={dataCurrent} {...flash} className={cn(className, flashClass)}>
      {children}
    </tr>
  );
}

/** Which way a column is sorted. */
export type SortDirection = "ascending" | "descending";

/** A table's sort: the column's key and its direction. */
export interface DataTableSort {
  key: string;
  direction: SortDirection;
}

/**
 * How much a column matters when the table is narrow: `high` always shows, `medium` hides when the table is under
 * 36rem wide, `low` under 48rem. The table measures its own container, not the window.
 */
export type ColumnPriority = "high" | "medium" | "low";

/** A table width at which a column starts to show (the table's own width, not the window's). */
export type TableBreakpoint =
  | "24rem"
  | "28rem"
  | "32rem"
  | "36rem"
  | "40rem"
  | "48rem"
  | "56rem"
  | "64rem";

/** One column of a {@link DataTable}. */
export interface DataTableColumn<Row> {
  key: string;
  header: ReactNode;
  cell: (row: Row) => ReactNode;
  /** `end` for numbers: right-aligned with tabular figures. */
  align?: "start" | "end";
  priority?: ColumnPriority;
  /** The column takes the remaining width and truncates its content (the title, the issue). */
  grow?: boolean;
  /** A width class for a fixed column (`w-28`). */
  width?: string;
  /** Makes the column sortable by this value; empty values (`null`) sort last either way. */
  sortValue?: (row: Row) => string | number | null | undefined;
}

/** Props of {@link DataTable}. */
export interface DataTableProps<Row> {
  /** The table's name (a hidden caption). */
  label: string;
  columns: readonly DataTableColumn<Row>[];
  rows: readonly Row[];
  rowKey: (row: Row) => string;
  /** Makes each row a link: the link sits in `linkColumn` and covers the whole row. */
  rowHref?: (row: Row) => string | undefined;
  /** The column that holds the row's link (the first by default). */
  linkColumn?: string;
  /** Draws the row links with the app's router; a plain `<a>` by default. Spread every prop it receives. */
  renderLink?: RenderLink;
  /** The key of the current row (the open run): a quiet fill and `aria-current`. */
  selectedKey?: string;
  /** Each row's state as a string: a row whose state changes takes a short ember fill (`ListRow`'s `highlightKey`). */
  rowHighlightKey?: (row: Row) => string;
  /** A controlled sort; without it the table keeps its own, starting at `defaultSort`. */
  sort?: DataTableSort | null;
  defaultSort?: DataTableSort | null;
  onSortChange?: (sort: DataTableSort) => void;
  /** Placeholder rows while the first page loads. */
  loading?: boolean;
  loadingRows?: number;
  /** What shows in place of the rows when there are none: usually an inline `EmptyState`. */
  empty?: ReactNode;
  /**
   * A visible title over the table ("Per role"); `label` names it for a screen reader already, so the title is
   * hidden from it.
   */
  title?: ReactNode;
  /**
   * The table widths at which `medium` and `low` columns start to show, for a table that lives in a narrow place
   * (a side panel) or a wide one: `{ medium: "36rem", low: "48rem" }` by default.
   */
  hideBelow?: { medium?: TableBreakpoint; low?: TableBreakpoint };
  /**
   * `page` (default): the table sits on the page. `card`: it draws its own flat card (the records of a page are
   * boxed like a `List` in a `Card`), with its title and header strip inside and the sticky header on the card.
   */
  surface?: "page" | "card";
  className?: string;
}

/** Each width's class, written out so the stylesheet has it. */
const SHOW_FROM: Record<TableBreakpoint, string> = {
  "24rem": "hidden @min-[24rem]:table-cell",
  "28rem": "hidden @min-[28rem]:table-cell",
  "32rem": "hidden @min-[32rem]:table-cell",
  "36rem": "hidden @min-[36rem]:table-cell",
  "40rem": "hidden @min-[40rem]:table-cell",
  "48rem": "hidden @min-[48rem]:table-cell",
  "56rem": "hidden @min-[56rem]:table-cell",
  "64rem": "hidden @min-[64rem]:table-cell",
};

const DEFAULT_HIDE_BELOW = { medium: "36rem", low: "48rem" } as const;

/** Props of {@link CellValue}. */
export interface CellValueProps {
  /** The formatted value, or `null`/`undefined` when the daemon does not have one. */
  value: ReactNode | null | undefined;
}

/** A table cell's value, or a faint dash when there is none (so "nothing" never reads as a zero). */
export function CellValue({ value }: CellValueProps) {
  return value === null || value === undefined ? (
    <span className="text-ink-faint">{MISSING}</span>
  ) : (
    value
  );
}

function compare(a: string | number | null | undefined, b: string | number | null | undefined) {
  const aEmpty = a === null || a === undefined || a === "";
  const bEmpty = b === null || b === undefined || b === "";
  if (aEmpty || bEmpty) {
    return aEmpty === bEmpty ? 0 : aEmpty ? 1 : -1;
  }
  if (typeof a === "number" && typeof b === "number") {
    return a - b;
  }
  return String(a).localeCompare(String(b), "en", { numeric: true });
}

function sorted<Row>(
  rows: readonly Row[],
  columns: readonly DataTableColumn<Row>[],
  sort: DataTableSort | null,
) {
  const column = columns.find((candidate) => candidate.key === sort?.key);
  if (sort === null || column?.sortValue === undefined) {
    return rows;
  }
  const value = column.sortValue;
  const sign = sort.direction === "ascending" ? 1 : -1;
  return [...rows].sort((a, b) => {
    const [x, y] = [value(a), value(b)];
    const empty = (v: unknown) => v === null || v === undefined || v === "";
    // Empty values stay last whichever way the column is sorted.
    return empty(x) || empty(y) ? compare(x, y) : sign * compare(x, y);
  });
}

/**
 * A fixed column's width lives on a box inside the cell: a cell's own width is only a hint, and the growing column
 * (100%) would squeeze it to its content.
 */
function Fit({ width, children }: { width: string | undefined; children: ReactNode }) {
  return width === undefined ? children : <div className={width}>{children}</div>;
}

function cellClass<Row>(
  column: DataTableColumn<Row>,
  hideBelow: { medium: TableBreakpoint; low: TableBreakpoint },
) {
  const priority = column.priority ?? "high";
  return cn(
    "px-2 first:pl-3 last:pr-3",
    column.align === "end" && "text-right tabular-nums",
    column.grow ? "w-full max-w-0" : "whitespace-nowrap",
    priority !== "high" && SHOW_FROM[hideBelow[priority]],
  );
}

/**
 * A table of records (runs, gates, stations): `<table>` semantics, aligned columns, numbers right-aligned and
 * tabular, optional sorting with `aria-sort`, a sticky header, row links, and empty and loading states. Columns
 * with a lower priority hide when the table's container is narrow.
 */
export function DataTable<Row>({
  label,
  columns,
  rows,
  rowKey,
  rowHref,
  linkColumn,
  renderLink = plainLink,
  selectedKey,
  rowHighlightKey,
  sort: controlled,
  defaultSort = null,
  onSortChange,
  loading = false,
  loadingRows = 5,
  empty,
  title,
  hideBelow,
  surface = "page",
  className,
}: DataTableProps<Row>) {
  const boxed = surface === "card";
  const hide = { ...DEFAULT_HIDE_BELOW, ...hideBelow };
  const [own, setOwn] = useState<DataTableSort | null>(defaultSort);
  const sort = controlled === undefined ? own : controlled;
  const linkKey = linkColumn ?? columns[0]?.key;

  const sortBy = (column: DataTableColumn<Row>) => {
    const next: DataTableSort =
      sort?.key === column.key
        ? {
            key: column.key,
            direction: sort.direction === "ascending" ? "descending" : "ascending",
          }
        : // Numbers start with the largest, words with A.
          { key: column.key, direction: column.align === "end" ? "descending" : "ascending" };
    if (controlled === undefined) {
      setOwn(next);
    }
    onSortChange?.(next);
  };

  const body = sorted(rows, columns, sort);

  return (
    <div
      data-table-surface={surface}
      className={cn(
        "@container min-w-0",
        // `overflow-clip` rounds the header strip's corners with the card's without becoming a scroll container,
        // so the header still sticks to the page while it scrolls.
        boxed && "overflow-clip rounded-card border border-surface-border bg-surface-card",
        className,
      )}
    >
      {title !== undefined && (
        <p
          aria-hidden
          className={cn("text-label font-medium text-ink-muted", boxed ? "px-3 pt-3 pb-1" : "mb-1")}
        >
          {title}
        </p>
      )}
      <table aria-busy={loading || undefined} className="w-full border-collapse text-body-sm">
        <caption className="sr-only">{label}</caption>
        <thead>
          <tr>
            {columns.map((column) => {
              const active = sort?.key === column.key ? sort.direction : null;
              const sortable = column.sortValue !== undefined;
              const Arrow = active === "ascending" ? ArrowUp : ArrowDown;
              return (
                <th
                  key={column.key}
                  scope="col"
                  aria-sort={sortable ? (active ?? "none") : undefined}
                  className={cn(
                    cellClass(column, hide),
                    "sticky top-0 z-(--fogon-z-sticky) h-8 border-b border-surface-border text-left text-label font-medium whitespace-nowrap text-ink-faint",
                    // On a card the header keeps the card's color.
                    boxed ? "bg-surface-card" : "bg-surface-background",
                    column.align === "end" && "text-right",
                  )}
                >
                  <Fit width={column.width}>
                    {sortable ? (
                      <button
                        type="button"
                        onClick={() => sortBy(column)}
                        className={cn(
                          "group/sort -mx-1 inline-flex h-6 items-center gap-1 rounded-control px-1 align-middle transition-colors hover:text-ink-foreground",
                          column.align === "end" && "flex-row-reverse",
                          active !== null && "text-ink-foreground",
                        )}
                      >
                        {column.header}
                        <Arrow
                          aria-hidden
                          size={12}
                          strokeWidth={2}
                          className={cn(
                            "shrink-0 transition-opacity",
                            active === null && "opacity-0 group-hover/sort:opacity-100",
                          )}
                        />
                      </button>
                    ) : (
                      <span className="inline-flex h-6 items-center align-middle">
                        {column.header}
                      </span>
                    )}
                  </Fit>
                </th>
              );
            })}
          </tr>
        </thead>
        <tbody>
          {loading ? (
            Array.from({ length: loadingRows }, (_, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: placeholders have no identity.
              <tr key={index} className="h-(--fogon-row-height) border-b border-surface-border/60">
                {columns.map((column) => (
                  <td key={column.key} className={cellClass(column, hide)}>
                    <Fit width={column.width}>
                      <Skeleton
                        className={cn(
                          "h-2.5",
                          column.grow ? (index % 2 === 0 ? "w-3/5" : "w-2/5") : "w-10",
                          column.align === "end" && "ml-auto",
                        )}
                      />
                    </Fit>
                  </td>
                ))}
              </tr>
            ))
          ) : body.length === 0 && empty !== undefined ? (
            <tr>
              <td colSpan={columns.length} className="py-6">
                {empty}
              </td>
            </tr>
          ) : (
            body.map((row) => {
              const key = rowKey(row);
              const href = rowHref?.(row);
              const current = selectedKey === key;
              return (
                <ChangeRow
                  key={key}
                  changeKey={rowHighlightKey?.(row)}
                  data-current={current ? "true" : undefined}
                  className={cn(
                    "h-(--fogon-row-height) border-b border-surface-border/60 text-ink-foreground transition-colors last:border-b-0",
                    href !== undefined && "relative",
                    current ? "bg-surface-raised" : "hover:bg-ui-hover",
                  )}
                >
                  {columns.map((column) => {
                    const content = column.cell(row);
                    return (
                      <td key={column.key} className={cellClass(column, hide)}>
                        <Fit width={column.width}>
                          {href !== undefined && column.key === linkKey ? (
                            renderLink({
                              href,
                              // The link's box covers the whole row, so the row is the target.
                              className:
                                "block truncate rounded-control after:absolute after:inset-0 after:rounded-control focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:outline-primary focus-visible:after:-outline-offset-2",
                              children: content,
                              ...(current ? { "aria-current": "true" as const } : {}),
                            })
                          ) : column.grow ? (
                            <div className="truncate">{content}</div>
                          ) : (
                            content
                          )}
                        </Fit>
                      </td>
                    );
                  })}
                </ChangeRow>
              );
            })
          )}
        </tbody>
      </table>
    </div>
  );
}
