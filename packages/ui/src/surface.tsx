import type { HTMLAttributes } from "react";
import { cn } from "./lib/cn.ts";

/** The chip tones: neutral, or one of the status colors (color means status, never decoration). */
export type ChipTone = "neutral" | "success" | "warning" | "failed" | "running";

/** Every tone, in the order the gallery shows them. */
export const CHIP_TONES: readonly ChipTone[] = [
  "neutral",
  "success",
  "warning",
  "failed",
  "running",
];

const TONES: Record<ChipTone, string> = {
  neutral: "border-surface-border text-ink-muted",
  success: "border-status-success text-status-success",
  warning: "border-status-warning text-status-warning",
  failed: "border-status-failed text-status-failed",
  running: "border-status-running text-status-running",
};

/** Props of {@link Chip}. */
export interface ChipProps extends HTMLAttributes<HTMLSpanElement> {
  /**
   * Neutral by default. A state (cooking, waiting, failed…) is a `StatusBadge`, not a colored chip; the tones stay
   * for the few labels that are not a state.
   */
  tone?: ChipTone;
  /**
   * `sm` (20 px) for counts and meta beside a title; `default` (24 px) for labels and filters. No tabular figures:
   * in Inter they widen the hyphen too (`claude-code` read `claude - code`); a count that changes in place adds
   * `tabular-nums` itself.
   */
  size?: "sm" | "default";
}

const CHIP_SIZE = {
  sm: "h-5 px-1.5 text-caption",
  default: "h-6 px-2 text-label",
} as const;

/** A short label or filter. It never wraps inside itself and never shrinks (`claude-code` stays one word). */
export function Chip({ tone = "neutral", size = "default", className, ...props }: ChipProps) {
  return (
    <span
      className={cn(
        "inline-flex shrink-0 items-center gap-1 rounded-chip border whitespace-nowrap",
        CHIP_SIZE[size],
        TONES[tone],
        className,
      )}
      {...props}
    />
  );
}

/**
 * How much room a card leaves around its content: `none` for a table that runs edge to edge, `list` (4 px) for a
 * `List` whose rows' hover fill keeps an edge, `sm` and `md` for other content.
 */
export type CardPadding = "none" | "list" | "sm" | "md";

const CARD_PADDING: Record<CardPadding, string> = {
  none: "p-0",
  list: "p-1",
  sm: "p-3",
  md: "p-4",
};

/** Props of {@link Card}. */
export interface CardProps extends HTMLAttributes<HTMLDivElement> {
  padding?: CardPadding;
}

/**
 * A flat container that groups related content (a list, a table, a form). Not one per list item, and never
 * nested in another card.
 */
export function Card({ padding = "md", className, ...props }: CardProps) {
  return (
    <div
      className={cn(
        "rounded-card border border-surface-border bg-surface-card text-ink-foreground",
        CARD_PADDING[padding],
        className,
      )}
      {...props}
    />
  );
}

/** A placeholder block that holds the shape of content that is loading. */
export function Skeleton({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      aria-hidden
      data-skeleton
      className={cn("animate-pulse rounded-control bg-ui-skeleton", className)}
      {...props}
    />
  );
}
