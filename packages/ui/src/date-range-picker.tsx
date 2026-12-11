import { CalendarDays, ChevronLeft, ChevronRight } from "lucide-react";
import { Popover } from "radix-ui";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { Button, IconButton } from "./button.tsx";
import { cn } from "./lib/cn.ts";
import {
  addDays,
  addMonths,
  dayOf,
  formatDate,
  type IsoDate,
  localToday,
  monthGrid,
  startOfMonth,
  weekdayOf,
  yearOf,
} from "./lib/dates.ts";
import type { ControlSize } from "./lib/size.ts";

/** A range of calendar days (`YYYY-MM-DD`), both ends included; `null` leaves that end open. */
export interface DateRange {
  since: IsoDate | null;
  until: IsoDate | null;
}

/** A shortcut: the last `days` days, today included. */
export interface DateRangePreset {
  label: string;
  days: number;
}

/** The presets shown by default. */
export const DEFAULT_DATE_PRESETS: readonly DateRangePreset[] = [
  { label: "Last 7 days", days: 7 },
  { label: "Last 30 days", days: 30 },
];

/** Props of {@link DateRangePicker}. */
export interface DateRangePickerProps {
  /** The accessible name ("Dates", "Stats period"); the trigger reads "<label>: <range>". */
  label: string;
  value: DateRange;
  onChange: (range: DateRange) => void;
  presets?: readonly DateRangePreset[];
  /** What the trigger says with no range. */
  placeholder?: string;
  /** The earliest and latest days that can be picked. */
  min?: IsoDate;
  max?: IsoDate;
  /** Today, `YYYY-MM-DD` (tests and stories pin it; the local date by default). */
  today?: IsoDate;
  /** 1 starts weeks on Monday (default), 0 on Sunday. */
  weekStartsOn?: 0 | 1;
  size?: ControlSize;
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  className?: string;
}

/** The range in words: "Dec 3 – Dec 10", with years only when a day is not in `today`'s year. */
export function formatDateRange(
  range: DateRange,
  today: IsoDate,
  placeholder = "Any date",
): string {
  const { since, until } = range;
  const withYear = [since, until].some((day) => day !== null && yearOf(day) !== yearOf(today));
  const day = (iso: IsoDate) =>
    formatDate(iso, { month: "short", day: "numeric", ...(withYear ? { year: "numeric" } : {}) });
  if (since !== null && until !== null) {
    return since === until ? day(since) : `${day(since)} – ${day(until)}`;
  }
  if (since !== null) {
    return `From ${day(since)}`;
  }
  if (until !== null) {
    return `Until ${day(until)}`;
  }
  return placeholder;
}

const MOVES: Record<string, (day: IsoDate, weekStartsOn: 0 | 1) => IsoDate> = {
  ArrowLeft: (day) => addDays(day, -1),
  ArrowRight: (day) => addDays(day, 1),
  ArrowUp: (day) => addDays(day, -7),
  ArrowDown: (day) => addDays(day, 7),
  Home: (day, start) => addDays(day, -((weekdayOf(day) - start + 7) % 7)),
  End: (day, start) => addDays(day, 6 - ((weekdayOf(day) - start + 7) % 7)),
  PageUp: (day) => addMonths(day, -1),
  PageDown: (day) => addMonths(day, 1),
};

function clamp(day: IsoDate, min: IsoDate | undefined, max: IsoDate | undefined): IsoDate {
  if (min !== undefined && day < min) {
    return min;
  }
  if (max !== undefined && day > max) {
    return max;
  }
  return day;
}

/**
 * Picks a range of days: presets on the left, a month grid on the right (the first click sets one end, the second
 * the other, in either order). The grid is an ARIA grid: arrows move by day and week, Home/End to the week's ends,
 * PageUp/PageDown by month, Enter or Space picks. Replaces the native date input.
 */
export function DateRangePicker({
  label,
  value,
  onChange,
  presets = DEFAULT_DATE_PRESETS,
  placeholder = "Any date",
  min,
  max,
  today = localToday(),
  weekStartsOn = 1,
  size = "default",
  open,
  defaultOpen = false,
  onOpenChange,
  className,
}: DateRangePickerProps) {
  const anchor = () => clamp(value.until ?? value.since ?? today, min, max);
  const [innerOpen, setInnerOpen] = useState(defaultOpen);
  const isOpen = open ?? innerOpen;
  const [pending, setPending] = useState<IsoDate | null>(null);
  const [focused, setFocused] = useState<IsoDate>(anchor);
  const [month, setMonth] = useState<IsoDate>(() => startOfMonth(anchor()));
  const grid = useRef<HTMLTableElement | null>(null);
  const moved = useRef(false);

  const setOpen = (next: boolean) => {
    if (next) {
      const day = anchor();
      setPending(null);
      setFocused(day);
      setMonth(startOfMonth(day));
    }
    if (open === undefined) {
      setInnerOpen(next);
    }
    onOpenChange?.(next);
  };

  const finish = (range: DateRange) => {
    onChange(range);
    setOpen(false);
  };

  const pick = (day: IsoDate) => {
    if (pending === null) {
      setPending(day);
      setFocused(day);
      return;
    }
    const [since, until] = pending <= day ? [pending, day] : [day, pending];
    finish({ since, until });
  };

  const focusDay = (day: IsoDate) => {
    const next = clamp(day, min, max);
    moved.current = true;
    setFocused(next);
    setMonth(startOfMonth(next));
  };

  // After a keyboard move, the focus follows the focused day (it may be in a month that just rendered).
  useEffect(() => {
    if (moved.current) {
      moved.current = false;
      grid.current?.querySelector<HTMLButtonElement>(`[data-day="${focused}"]`)?.focus();
    }
  }, [focused]);

  const onGridKeyDown = (event: KeyboardEvent<HTMLTableElement>) => {
    const move = MOVES[event.key];
    if (move === undefined) {
      return;
    }
    event.preventDefault();
    focusDay(move(focused, weekStartsOn));
  };

  const [since, until] = pending !== null ? [pending, pending] : [value.since, value.until];
  const inRange = (day: IsoDate) =>
    since !== null && until !== null && day >= since && day <= until;
  const isEnd = (day: IsoDate) => day === since || day === until;
  const weeks = monthGrid(month, weekStartsOn);
  const monthLabel = formatDate(month, { month: "long", year: "numeric" });
  const text = formatDateRange(value, today, placeholder);

  return (
    <Popover.Root open={isOpen} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <Button
          size={size}
          aria-label={`${label}: ${text}`}
          className={cn(
            "justify-start font-normal tabular-nums",
            value.since === null && value.until === null && "text-ink-muted",
            className,
          )}
        >
          <CalendarDays aria-hidden size={16} strokeWidth={1.75} className="text-ink-faint" />
          {text}
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          aria-label={label}
          align="start"
          sideOffset={4}
          collisionPadding={8}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            grid.current?.querySelector<HTMLButtonElement>('[tabindex="0"]')?.focus();
          }}
          className="fogon-pop z-(--fogon-z-popover) flex max-w-[calc(100vw-1rem)] gap-3 rounded-card border border-surface-border bg-surface-raised p-3 text-ink-foreground shadow-overlay"
        >
          <div className="flex w-32 shrink-0 flex-col gap-0.5 border-r border-surface-border pr-3">
            {presets.map((preset) => (
              <Button
                key={preset.label}
                variant="ghost"
                size="sm"
                className="justify-start px-2 font-normal"
                onClick={() => finish({ since: addDays(today, -(preset.days - 1)), until: today })}
              >
                {preset.label}
              </Button>
            ))}
            <Button
              variant="ghost"
              size="sm"
              className="justify-start px-2 font-normal"
              onClick={() => finish({ since: null, until: null })}
            >
              {placeholder}
            </Button>
          </div>
          <div className="flex flex-col gap-2">
            <div className="flex items-center justify-between gap-2">
              <IconButton
                label="Previous month"
                size="sm"
                onClick={() => setMonth(addMonths(month, -1))}
              >
                <ChevronLeft aria-hidden size={16} strokeWidth={1.75} />
              </IconButton>
              <p aria-hidden className="text-body-sm font-medium">
                {monthLabel}
              </p>
              <IconButton
                label="Next month"
                size="sm"
                onClick={() => setMonth(addMonths(month, 1))}
              >
                <ChevronRight aria-hidden size={16} strokeWidth={1.75} />
              </IconButton>
            </div>
            <table
              ref={grid}
              // biome-ignore lint/a11y/noNoninteractiveElementToInteractiveRole: the ARIA date grid pattern is a table with role grid.
              role="grid"
              aria-label={monthLabel}
              aria-multiselectable
              onKeyDown={onGridKeyDown}
              className="border-collapse"
            >
              <thead>
                <tr>
                  {(weeks[0] ?? []).map((day) => (
                    <th
                      key={day}
                      scope="col"
                      abbr={formatDate(day, { weekday: "long" })}
                      className="pb-1 text-caption font-medium text-ink-faint"
                    >
                      {formatDate(day, { weekday: "short" }).slice(0, 2)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {weeks.map((week) => (
                  <tr key={week[0]}>
                    {week.map((day) => {
                      const selected = inRange(day);
                      const end = isEnd(day);
                      const outside = day.slice(0, 7) !== month.slice(0, 7);
                      const disabled =
                        (min !== undefined && day < min) || (max !== undefined && day > max);
                      return (
                        // biome-ignore lint/a11y/useAriaPropsSupportedByRole: a cell of a role-grid table is a gridcell.
                        <td
                          key={day}
                          aria-selected={selected || end}
                          className={cn("p-0", selected && !end && "bg-primary/12")}
                        >
                          <button
                            type="button"
                            data-day={day}
                            tabIndex={day === focused ? 0 : -1}
                            disabled={disabled}
                            aria-label={formatDate(day, {
                              weekday: "long",
                              month: "long",
                              day: "numeric",
                              year: "numeric",
                            })}
                            aria-current={day === today ? "date" : undefined}
                            onClick={() => pick(day)}
                            onFocus={() => setFocused(day)}
                            className={cn(
                              "flex size-8 items-center justify-center rounded-control text-body-sm tabular-nums transition-colors hover:bg-surface-border focus-visible:outline-offset-0 disabled:pointer-events-none disabled:text-ink-quiet",
                              outside ? "text-ink-faint" : "text-ink-foreground",
                              day === today && "font-semibold text-primary",
                              end && "bg-primary text-primary-foreground hover:bg-primary",
                            )}
                          >
                            {dayOf(day)}
                          </button>
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
            <p aria-live="polite" className="text-label text-ink-muted">
              {pending !== null
                ? `${formatDateRange({ since: pending, until: pending }, today)}: pick the other end`
                : value.since === null && value.until === null
                  ? // The shortcut on the left already says "Any date": the footer says what to do instead.
                    "Pick the first day"
                  : text}
            </p>
          </div>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
