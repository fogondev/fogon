import type { HTMLAttributes } from "react";
import type { Instant } from "./labels.ts";
import { cn } from "./lib/cn.ts";
import { Timestamp } from "./timestamp.tsx";

/** Props of {@link DaySeparator}. */
export interface DaySeparatorProps extends HTMLAttributes<HTMLElement> {
  /** The day, in words: `dayLabel(at)` ("Today", "Yesterday", "Dec 8"). */
  label: string;
  /** `li` inside a thread's list (an `<hr>` cannot be a list's child); `div` (default) elsewhere. */
  as?: "li" | "div";
}

/**
 * A day's line across a thread or a log: a static separator named by its day, a hairline each side of the label.
 * The room above it is the caller's (a thread puts more above it than between two messages).
 */
export function DaySeparator({ label, as: Root = "div", className, ...props }: DaySeparatorProps) {
  return (
    // An <hr> cannot be a child of <ol> and cannot hold a label: a separator role on the element instead.
    <Root
      role="separator"
      aria-label={label}
      className={cn("flex items-center gap-3 text-label text-ink-muted", className)}
      {...props}
    >
      <span aria-hidden className="h-px flex-1 bg-surface-border" />
      <span className="font-medium">{label}</span>
      <span aria-hidden className="h-px flex-1 bg-surface-border" />
    </Root>
  );
}

/** The class that makes an element the group whose hover or focus shows its {@link HoverTime}. */
export const HOVER_GROUP = "group/hover";

/** Props of {@link HoverTime}. */
export interface HoverTimeProps {
  at: Instant;
  /** A fixed zone (tests and the gallery); the local zone by default. */
  timeZone?: string;
  className?: string;
}

/**
 * The time of an item that does not need it in view (a message inside a run of its author): quiet, shown while
 * the pointer or the focus is inside the nearest {@link HOVER_GROUP}.
 */
export function HoverTime({ at, timeZone, className }: HoverTimeProps) {
  return (
    <Timestamp
      at={at}
      format="time"
      timeZone={timeZone}
      className={cn(
        "text-caption text-ink-faint opacity-0 transition-opacity group-focus-within/hover:opacity-100 group-hover/hover:opacity-100",
        className,
      )}
    />
  );
}
