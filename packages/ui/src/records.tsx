import type { ReactNode } from "react";
import { cn } from "./lib/cn.ts";
import { Timestamp } from "./timestamp.tsx";

/** Which way a {@link StatCard}'s change reads: `negative` for worse (cost up), `positive` for better. */
export type DeltaTone = "positive" | "negative" | "neutral";

const DELTA: Record<DeltaTone, string> = {
  positive: "text-status-success",
  negative: "text-status-failed",
  neutral: "text-ink-muted",
};

/** Props of {@link StatCard}. */
export interface StatCardProps {
  label: ReactNode;
  /** The figure, already formatted (`$1.36`, `99.4k`). */
  value: ReactNode;
  /** A line under the figure: the period, what it counts. */
  hint?: ReactNode;
  /** The change against the previous period. */
  delta?: { label: string; tone?: DeltaTone };
  className?: string;
}

/**
 * One figure with its label (runs, tokens, cost): quiet, flat, tabular. Use three or four in a row, not a wall of
 * identical cards; the figure is the title size, not a display hero.
 */
export function StatCard({ label, value, hint, delta, className }: StatCardProps) {
  return (
    <dl
      className={cn(
        "flex min-w-0 flex-col gap-1 rounded-card border border-surface-border bg-surface-card px-4 py-3",
        className,
      )}
    >
      <dt className="truncate text-label text-ink-muted">{label}</dt>
      <dd className="flex items-baseline gap-2 text-title font-semibold text-ink-foreground tabular-nums">
        {value}
        {delta !== undefined && (
          <span
            className={cn("text-label font-medium tabular-nums", DELTA[delta.tone ?? "neutral"])}
          >
            {delta.label}
          </span>
        )}
      </dd>
      {hint !== undefined && <dd className="truncate text-label text-ink-faint">{hint}</dd>}
    </dl>
  );
}

/** One entry of a {@link KeyValue}. */
export interface KeyValueItem {
  label: ReactNode;
  value: ReactNode;
  /** One line that explains the label (what a knob does). */
  hint?: ReactNode;
}

/** Props of {@link KeyValue}. */
export interface KeyValueProps {
  items: readonly KeyValueItem[];
  /** `rows` (default): label beside value, labels aligned in one column. `grid`: label above value, in columns. */
  layout?: "rows" | "grid";
  className?: string;
}

/** Labeled values as a definition list (a station's settings, an issue's facts), aligned. */
export function KeyValue({ items, layout = "rows", className }: KeyValueProps) {
  const grid = layout === "grid";
  return (
    <dl
      data-layout={layout}
      className={cn(
        "min-w-0 text-body-sm",
        grid
          ? "grid grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] gap-x-6 gap-y-4"
          : "grid grid-cols-[fit-content(14rem)_minmax(0,1fr)] gap-x-8 gap-y-3",
        className,
      )}
    >
      {items.map((item, index) => (
        <div
          // biome-ignore lint/suspicious/noArrayIndexKey: the items are positional; labels may be nodes.
          key={index}
          className={grid ? "flex min-w-0 flex-col gap-0.5" : "contents"}
        >
          <dt className="min-w-0 text-ink-muted">
            {item.label}
            {item.hint !== undefined && (
              <span className="block text-label text-ink-faint">{item.hint}</span>
            )}
          </dt>
          <dd className="min-w-0 break-words text-ink-foreground">{item.value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** One event of a {@link Timeline}. */
export interface TimelineItem {
  id: string;
  /** When it happened (RFC 3339 from the daemon). */
  at: string;
  /** A 14 px Lucide icon for its kind (a terminal for a command, a file for an edit); a dot by default. */
  icon?: ReactNode;
  /** Who did it: a station name, or an avatar and a name. */
  actor?: ReactNode;
  /** What happened, in words ("Ran", "Edited", "Moved to the pass"). */
  text: ReactNode;
  /** What it happened to: a command, a path, a branch, in mono. */
  object?: string;
  /** A `path` is cut from the start, so its file name stays in view. */
  objectKind?: "path" | "command";
}

/** Props of {@link Timeline}. */
export interface TimelineProps {
  items: readonly TimelineItem[];
  /** A fixed zone (tests and the gallery); the local zone by default. */
  timeZone?: string;
  className?: string;
}

/** Events in order, top to bottom: time, kind, who, what, and the object in mono, joined by a quiet line. */
export function Timeline({ items, timeZone, className }: TimelineProps) {
  return (
    <ol className={cn("flex min-w-0 flex-col", className)}>
      {items.map((item, index) => (
        <li key={item.id} className="relative flex min-w-0 gap-3 pb-3 last:pb-0">
          {index < items.length - 1 && (
            <span
              aria-hidden
              className="absolute top-6 bottom-0 left-2.5 w-px -translate-x-1/2 bg-surface-border"
            />
          )}
          <span
            aria-hidden
            className="mt-0.5 grid size-5 shrink-0 place-items-center rounded-full bg-surface-raised text-ink-muted ring-1 ring-surface-border ring-inset"
          >
            {item.icon ?? <span className="size-1.5 rounded-full bg-ink-faint" />}
          </span>
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <div className="flex min-w-0 items-baseline gap-2 text-body-sm">
              <span className="min-w-0 flex-1 truncate text-ink-muted">
                {item.actor !== undefined && (
                  <span className="font-medium text-ink-foreground">{item.actor} </span>
                )}
                {item.text}
              </span>
              <span className="shrink-0 text-label text-ink-faint">
                <Timestamp at={item.at} format="time" timeZone={timeZone} />
              </span>
            </div>
            {item.object !== undefined &&
              (item.objectKind === "path" ? (
                // Right-to-left puts the ellipsis at the start; the inner span keeps the path's own order.
                <span dir="rtl" className="truncate text-left font-mono text-label text-ink-muted">
                  <span dir="ltr">{item.object}</span>
                </span>
              ) : (
                <span className="truncate font-mono text-label text-ink-muted">{item.object}</span>
              ))}
          </div>
        </li>
      ))}
    </ol>
  );
}
