import { ChevronRight } from "lucide-react";
import {
  createContext,
  type HTMLAttributes,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  useContext,
  useId,
  useLayoutEffect,
  useRef,
} from "react";
import { useChangeFlash } from "./change-flash.ts";
import { cn } from "./lib/cn.ts";
import { plainLink, type RenderLink } from "./lib/link.tsx";
import { useRovingFocus } from "./lib/roving.ts";
import { Skeleton } from "./surface.tsx";

/** What a list tells its rows: whether it is a listbox, and its choice. */
interface ListContext {
  listbox: boolean;
  value: string | undefined;
  select: (value: string) => void;
}

const Context = createContext<ListContext>({ listbox: false, value: undefined, select: () => {} });

// The row's focusable element is the first child of its item; the actions come after it.
const ROVING = {
  items: (root: HTMLElement) => [
    ...root.querySelectorAll<HTMLElement>("[data-list-item] > :first-child"),
  ],
  current: (root: HTMLElement) =>
    root.querySelector<HTMLElement>("[data-list-item][data-current='true'] > :first-child"),
};

/** The focusable controls inside a row's actions. */
const ACTION_TARGETS = "[data-list-actions] :is(button, a[href], input, [tabindex])";

/**
 * Right arrow from a row goes into its actions, left arrow comes back; inside the actions the two arrows move
 * between them. Up and down from an action go back to the rows.
 */
function moveAcrossActions(event: KeyboardEvent<HTMLElement>) {
  if (!(event.target instanceof HTMLElement)) {
    return;
  }
  const item = event.target.closest<HTMLElement>("[data-list-item]");
  if (item === null) {
    return;
  }
  const row = item.firstElementChild as HTMLElement | null;
  const actions = [...item.querySelectorAll<HTMLElement>(ACTION_TARGETS)];
  const index = actions.indexOf(event.target);
  let next: HTMLElement | null | undefined;
  if (event.key === "ArrowRight") {
    next = index === -1 ? actions[0] : actions[index + 1];
  } else if (event.key === "ArrowLeft" && index !== -1) {
    next = index === 0 ? row : actions[index - 1];
  } else if ((event.key === "ArrowUp" || event.key === "ArrowDown") && index !== -1) {
    next = row;
  }
  if (next !== null && next !== undefined) {
    event.preventDefault();
    next.focus();
  }
}

/** Props of {@link List}. */
export interface ListProps extends Omit<HTMLAttributes<HTMLUListElement>, "onChange"> {
  /** The list's accessible name ("The rail", "Files touched"). */
  label: string;
  /** With `onValueChange`, the list is a listbox: the picked row's `value`. */
  value?: string;
  /** Makes the list a listbox whose rows are options: Enter, Space or a click picks one. */
  onValueChange?: (value: string) => void;
  ref?: Ref<HTMLUListElement>;
}

/**
 * Compact rows in one surface (never a stack of cards). The list is one tab stop and the arrow keys, Home and
 * End move between its rows. Rows are links (`href`), buttons (`onSelect`) or, in a listbox (`onValueChange`),
 * options.
 */
export function List({
  label,
  value,
  onValueChange,
  className,
  children,
  ref,
  ...props
}: ListProps) {
  const root = useRef<HTMLUListElement | null>(null);
  const roving = useRovingFocus(root, ROVING);
  // Row actions are not tab stops (the list is one): the arrow keys reach them from their row.
  useLayoutEffect(() => {
    for (const action of root.current?.querySelectorAll<HTMLElement>(ACTION_TARGETS) ?? []) {
      action.tabIndex = -1;
    }
  });
  const listbox = onValueChange !== undefined;
  return (
    <Context.Provider value={{ listbox, value, select: onValueChange ?? (() => {}) }}>
      {/* The handlers serve the rows' roving focus: the keys come from the links and options inside. */}
      {/* biome-ignore lint/a11y/noNoninteractiveElementInteractions: delegated from the focusable rows. */}
      <ul
        ref={(node) => {
          root.current = node;
          if (typeof ref === "function") {
            ref(node);
          } else if (ref !== null && ref !== undefined) {
            ref.current = node;
          }
        }}
        role={listbox ? "listbox" : undefined}
        aria-label={label}
        onFocus={roving.onFocus}
        onKeyDown={(event) => {
          moveAcrossActions(event);
          if (!event.defaultPrevented) {
            roving.onKeyDown(event);
          }
        }}
        className={cn("flex min-w-0 flex-col", className)}
        {...props}
      >
        {children}
      </ul>
    </Context.Provider>
  );
}

/** Props of {@link ListGroup}. */
export interface ListGroupProps {
  /** The group's heading ("Today", "At the pass"); it names the group. */
  title: ReactNode;
  count?: number;
  children: ReactNode;
  className?: string;
}

/** A labeled run of rows inside a {@link List}; its heading sticks while the rows scroll under it. */
export function ListGroup({ title, count, children, className }: ListGroupProps) {
  const { listbox } = useContext(Context);
  const headingId = useId();
  return (
    <li role={listbox ? "none" : undefined} className={cn("flex flex-col", className)}>
      <div className="sticky top-0 z-(--fogon-z-sticky) flex h-7 items-center gap-2 bg-surface-background px-2 text-label font-medium text-ink-faint">
        <span id={headingId}>{title}</span>
        {count !== undefined && <span className="font-normal tabular-nums">{count}</span>}
      </div>
      <ul
        role={listbox ? "group" : undefined}
        aria-labelledby={headingId}
        className="flex flex-col"
      >
        {children}
      </ul>
    </li>
  );
}

/** Props of {@link ListRow}. */
export interface ListRowProps {
  /** The row's name: one line, truncated. */
  title: ReactNode;
  /** A second, muted line; the row grows from 32 to 48 px. */
  description?: ReactNode;
  /** A fixed-size avatar, icon or status dot before the title. */
  leading?: ReactNode;
  /** Right-aligned, muted and tabular: a time, a count, a badge. */
  trailing?: ReactNode;
  /** Row actions (ghost `xs` buttons, a `Menu`): with a mouse they appear on hover or focus, over `trailing`. */
  actions?: ReactNode;
  /** The row is a link to `href`. */
  href?: string;
  /** Draws the link with the app's router; a plain `<a>` by default. Spread every prop it receives. */
  renderLink?: RenderLink;
  /** The row is a button. */
  onSelect?: () => void;
  /** In a listbox, the option's value. */
  value?: string;
  /** The row is the current one (the open issue): a quiet fill, `aria-current` on the link. */
  selected?: boolean;
  disabled?: boolean;
  /** A trailing chevron for rows that open a detail page. */
  chevron?: boolean;
  /**
   * Content under the row, aligned with the title: a warning, a decision's outcome, a command to copy. The row
   * grows to fit, its title wraps instead of being cut, and its trailing content moves under the title when the
   * row is narrow. It sits outside the row's link or button, so it may hold controls. `null` makes a tall row
   * with nothing under it, so a row without a warning matches its neighbours.
   */
  body?: ReactNode;
  /**
   * The row's state as a string (`cooking`, `failed`): when it changes the row takes a short ember fill that fades
   * out, so a live board shows what just changed. Not on the row's first render.
   */
  highlightKey?: string;
  className?: string;
  /** `data-*` markers go on the row's link, button or option (a screen finds its row again with them). */
  [data: `data-${string}`]: string | undefined;
}

/** Hover-only actions need a pointer that hovers; on touch they stay visible, after the trailing content. */
const ACTIONS =
  "flex shrink-0 items-center gap-1 pr-1 [@media(hover:hover)_and_(pointer:fine)]:absolute [@media(hover:hover)_and_(pointer:fine)]:inset-y-0 [@media(hover:hover)_and_(pointer:fine)]:right-1 [@media(hover:hover)_and_(pointer:fine)]:opacity-0 [@media(hover:hover)_and_(pointer:fine)]:transition-opacity [@media(hover:hover)_and_(pointer:fine)]:group-focus-within/row:opacity-100 [@media(hover:hover)_and_(pointer:fine)]:group-hover/row:opacity-100";

/** What `trailing` does while the actions show over it. */
const TRAILING_UNDER_ACTIONS =
  "[@media(hover:hover)_and_(pointer:fine)]:transition-opacity [@media(hover:hover)_and_(pointer:fine)]:group-focus-within/row:opacity-0 [@media(hover:hover)_and_(pointer:fine)]:group-hover/row:opacity-0";

/**
 * One row of a {@link List}: leading, title and description, trailing, and actions on hover. 32 px with one line,
 * 48 px with two; hover and selection are quiet fills.
 */
export function ListRow({
  title,
  description,
  leading,
  trailing,
  actions,
  href,
  renderLink = plainLink,
  onSelect,
  value,
  selected = false,
  disabled = false,
  chevron = false,
  body: under,
  highlightKey,
  className,
  ...data
}: ListRowProps) {
  const list = useContext(Context);
  const { className: flashClass, ...flash } = useChangeFlash(highlightKey);
  const isOption = list.listbox && value !== undefined;
  const current = isOption ? list.value === value : selected;
  const tall = under !== undefined;

  const chevronIcon = chevron && (
    <ChevronRight
      aria-hidden
      size={16}
      strokeWidth={1.75}
      className="shrink-0 text-ink-faint transition-colors group-hover/row:text-ink-muted"
    />
  );
  const trailingClass = cn(
    "flex shrink-0 items-center gap-2 text-label text-ink-faint tabular-nums",
    actions !== undefined && TRAILING_UNDER_ACTIONS,
  );

  // A tall row: the leading item and the text sit on the row's grid, so the body below lines up with the title.
  const tallBody = (
    <>
      {leading !== undefined && <span className="flex min-h-5 items-center">{leading}</span>}
      <span className="flex min-w-0 flex-wrap items-start gap-x-4 gap-y-2">
        <span className="flex min-w-[min(100%,12rem)] flex-1 flex-col gap-0.5">
          <span className="text-body text-ink-foreground">{title}</span>
          {description !== undefined && (
            <span className="text-body-sm text-ink-muted">{description}</span>
          )}
        </span>
        {trailing !== undefined && (
          <span className={cn(trailingClass, "flex-wrap")}>{trailing}</span>
        )}
        {chevronIcon}
      </span>
    </>
  );

  const body = tall ? (
    tallBody
  ) : (
    <>
      {leading !== undefined && <span className="flex shrink-0 items-center">{leading}</span>}
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate text-body text-ink-foreground">{title}</span>
        {description !== undefined && (
          <span className="truncate text-body-sm text-ink-muted">{description}</span>
        )}
      </span>
      {trailing !== undefined && <span className={trailingClass}>{trailing}</span>}
      {chevronIcon}
    </>
  );

  const target = cn(
    "min-w-0 rounded-control px-2 text-left focus-visible:outline-offset-[-2px]",
    tall
      ? "col-span-full grid grid-cols-subgrid items-start py-2.5"
      : "flex h-full flex-1 items-center gap-3",
    disabled && "cursor-not-allowed opacity-60",
  );

  let element: ReactNode;
  if (isOption) {
    const pick = () => {
      if (!disabled) {
        list.select(value);
      }
    };
    element = (
      // biome-ignore lint/a11y/useFocusableInteractive: the list's roving focus sets its tabindex.
      <div
        role="option"
        aria-selected={current}
        aria-disabled={disabled || undefined}
        onClick={pick}
        onKeyDown={(event: KeyboardEvent<HTMLDivElement>) => {
          if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            pick();
          }
        }}
        className={cn(target, "cursor-default")}
        {...data}
      >
        {body}
      </div>
    );
  } else if (href !== undefined && !disabled) {
    element = renderLink({
      ...data,
      href,
      className: target,
      children: body,
      ...(current ? { "aria-current": "true" as const } : {}),
    });
  } else if (onSelect !== undefined) {
    element = (
      <button
        type="button"
        disabled={disabled}
        aria-current={current || undefined}
        onClick={onSelect}
        className={target}
        {...data}
      >
        {body}
      </button>
    );
  } else {
    element = (
      <div aria-disabled={disabled || undefined} className={target} {...data}>
        {body}
      </div>
    );
  }

  return (
    <li
      role={list.listbox ? "none" : undefined}
      data-list-item
      data-list-row
      data-current={current ? "true" : undefined}
      data-body={tall ? "true" : undefined}
      {...flash}
      className={cn(
        "group/row relative min-w-0 rounded-control transition-colors",
        tall
          ? cn(
              "grid gap-x-3",
              leading === undefined
                ? "grid-cols-[minmax(0,1fr)]"
                : "grid-cols-[auto_minmax(0,1fr)]",
            )
          : cn(
              "flex items-center",
              description === undefined
                ? "h-(--fogon-row-height)"
                : "h-(--fogon-row-height-two-line)",
            ),
        current ? "bg-surface-raised" : !disabled && "hover:bg-ui-hover",
        flashClass,
        className,
      )}
    >
      {element}
      {tall && under !== null && under !== false && (
        <div
          className={cn(
            "min-w-0 pr-2 pb-2.5",
            leading === undefined ? "col-start-1 pl-2" : "col-start-2",
          )}
        >
          {under}
        </div>
      )}
      {actions !== undefined && (
        <span data-list-actions className={ACTIONS}>
          {actions}
        </span>
      )}
    </li>
  );
}

/** Props of {@link ListSkeleton}. */
export interface ListSkeletonProps {
  /** The accessible name of the list that is loading. */
  label: string;
  rows?: number;
  /** Two-line rows (48 px). */
  twoLine?: boolean;
  /** A round placeholder for the leading avatar. */
  leading?: boolean;
  className?: string;
}

/** The shape of a {@link List} while it loads. */
export function ListSkeleton({
  label,
  rows = 3,
  twoLine = false,
  leading = false,
  className,
}: ListSkeletonProps) {
  return (
    <ul aria-label={label} aria-busy="true" className={cn("flex flex-col", className)}>
      {Array.from({ length: rows }, (_, index) => (
        <li
          // biome-ignore lint/suspicious/noArrayIndexKey: placeholders have no identity.
          key={index}
          className={cn(
            "flex items-center gap-3 px-2",
            twoLine ? "h-(--fogon-row-height-two-line)" : "h-(--fogon-row-height)",
          )}
        >
          {leading && (
            <Skeleton className={cn("shrink-0 rounded-full", twoLine ? "size-8" : "size-5")} />
          )}
          <span className="flex flex-1 flex-col gap-1.5">
            <Skeleton className={cn("h-2.5", index % 2 === 0 ? "w-2/5" : "w-1/3")} />
            {twoLine && <Skeleton className="h-2 w-1/4" />}
          </span>
          <Skeleton className="h-2.5 w-8 shrink-0" />
        </li>
      ))}
    </ul>
  );
}

/** One named column of {@link ListColumns}. */
export interface ListColumn {
  label: ReactNode;
  /** The width class the rows' trailing item of this column uses too (`w-28`), so they line up. */
  width: string;
}

/** Props of {@link ListColumns}. */
export interface ListColumnsProps {
  /** The name over the rows' titles ("Station"). */
  title: ReactNode;
  /** The trailing columns, in the rows' order, each with the width its rows use. */
  columns?: readonly ListColumn[];
  /** The width class of the rows' leading item (`w-7` for a 28 px avatar), so the title column lines up. */
  leading?: string;
  /** The rows end with a chevron: keep its room. */
  chevron?: boolean;
  className?: string;
}

/**
 * The column names over a {@link List} whose rows line up their trailing items as columns (provider, runtime).
 * The rows already say the same to a screen reader, so it is for the eyes only. It goes right above the list, in
 * the same surface, with the list's `p-1` inset accounted for.
 */
export function ListColumns({
  title,
  columns = [],
  leading,
  chevron = false,
  className,
}: ListColumnsProps) {
  return (
    <div
      aria-hidden
      className={cn(
        "flex h-8 items-center gap-3 border-b border-surface-border px-3 text-label font-medium text-ink-faint",
        className,
      )}
    >
      {leading !== undefined && <span className={cn("shrink-0", leading)} />}
      <span className="min-w-0 flex-1">{title}</span>
      {columns.length > 0 && (
        <span className="flex shrink-0 items-center gap-2">
          {columns.map((column, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: the columns are positional.
            <span key={index} className={column.width}>
              {column.label}
            </span>
          ))}
        </span>
      )}
      {chevron && <span className="w-4 shrink-0" />}
    </div>
  );
}
