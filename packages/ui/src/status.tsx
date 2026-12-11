import { STATUSES, type StatusKey, type StatusMeaning } from "@fogon/ui-tokens/status";
import type { HTMLAttributes, ReactNode } from "react";
import { cn } from "./lib/cn.ts";

/** The classes of a status tone: its dot, the dot's ring, and the badge's tint. Written out so Tailwind sees them. */
const TONE: Record<StatusMeaning["tone"], { dot: string; ring: string; tint: string }> = {
  "ink-faint": { dot: "bg-ink-faint", ring: "ring-ink-faint/20", tint: "bg-ink-faint/10" },
  "status-running": {
    dot: "bg-status-running",
    ring: "ring-status-running/25",
    tint: "bg-status-running/10",
  },
  "status-waiting": {
    dot: "bg-status-waiting",
    ring: "ring-status-waiting/25",
    tint: "bg-status-waiting/10",
  },
  "status-warning": {
    dot: "bg-status-warning",
    ring: "ring-status-warning/25",
    tint: "bg-status-warning/10",
  },
  "status-failed": {
    dot: "bg-status-failed",
    ring: "ring-status-failed/25",
    tint: "bg-status-failed/10",
  },
  "status-completed": {
    dot: "bg-status-completed",
    ring: "ring-status-completed/25",
    tint: "bg-status-completed/10",
  },
};

/**
 * The dot's shape, so a state reads without its color too: idle is an empty ring (nothing on the burner), blocked
 * a square (stopped; it shares its color with waiting), every other state a filled dot.
 */
const SHAPE: Record<StatusKey, string> = {
  idle: "rounded-full bg-transparent ring-ink-faint ring-[1.5px] ring-inset",
  cooking: "rounded-full",
  waiting: "rounded-full",
  blocked: "rounded-[1px]",
  failed: "rounded-full",
  done: "rounded-full",
};

/** Props of {@link StatusDot}. */
export interface StatusDotProps extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
  status: StatusKey;
  /** The accessible name; the vocabulary's label by default. */
  label?: string;
  /** Hide it from assistive technology, when a visible label says the same thing next to it. */
  decorative?: boolean;
  /** Pulse while cooking (the default); `false` keeps even a cooking dot still. */
  pulse?: boolean;
}

/**
 * A state as a dot with a ring, in the status vocabulary's color. Only `cooking` pulses, and only when motion is
 * allowed. For rows, the sidebar and avatars; next to text, use {@link StatusBadge}.
 */
export function StatusDot({
  status,
  label,
  decorative = false,
  pulse = true,
  className,
  ...props
}: StatusDotProps) {
  const meaning = STATUSES[status];
  const tone = TONE[meaning.tone];
  const live = pulse && meaning.live;
  return (
    <span
      data-status-dot
      data-live={live ? "true" : "false"}
      {...(decorative
        ? { "aria-hidden": true }
        : { role: "img", "aria-label": label ?? meaning.label })}
      className={cn(
        "relative inline-block size-2 shrink-0 ring-2",
        tone.dot,
        tone.ring,
        SHAPE[status],
        live && "fogon-status-live",
        className,
      )}
      {...props}
    />
  );
}

/** Props of {@link StatusBadge}. */
export interface StatusBadgeProps extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
  status: StatusKey;
  /** A more precise label ("In development") that keeps the state's color; the vocabulary's label by default. */
  label?: string;
  /** `sm` (20 px) in rows and tables, `default` (24 px) in headers. */
  size?: "sm" | "default";
}

const BADGE_SIZE = {
  sm: "h-5 gap-1.5 px-1.5 text-label",
  default: "h-6 gap-2 px-2 text-body-sm",
} as const;

/**
 * A state with its dot and its label, one look for stations, runs and issues. The label stays in the ink color
 * (readable in both themes); the color lives in the dot and a light tint, so a badge never reads as a warning.
 */
export function StatusBadge({
  status,
  label,
  size = "default",
  className,
  ...props
}: StatusBadgeProps) {
  const meaning = STATUSES[status];
  return (
    <span
      data-status={status}
      className={cn(
        "inline-flex shrink-0 items-center rounded-chip font-medium whitespace-nowrap text-ink-foreground",
        BADGE_SIZE[size],
        TONE[meaning.tone].tint,
        className,
      )}
      {...props}
    >
      <StatusDot status={status} decorative className="size-1.5" />
      {label ?? meaning.label}
    </span>
  );
}

/** The pill's fill and ink per state: the fire's tint for the kitchen at work, the state's tint otherwise. */
const PILL_TONE: Record<StatusKey, string> = {
  cooking: "bg-fire-tint text-fire-highlight",
  waiting: "bg-fire-tint text-fire-highlight",
  idle: "bg-surface-raised text-ink-muted",
  blocked: "bg-status-warning/10 text-ink-foreground",
  failed: "bg-status-failed/10 text-ink-foreground",
  done: "bg-status-completed/10 text-ink-foreground",
};

/** Props of {@link StatusPill}. */
export interface StatusPillProps extends Omit<HTMLAttributes<HTMLSpanElement>, "children"> {
  status: StatusKey;
  /** The live state in words, from real data ("Kitchen is hot · 4 burners on"). */
  children: ReactNode;
}

/**
 * A page's live state beside its title (`PageHeader`'s `status`): an 8 px dot that pulses while cooking and the
 * state in words, on the fire's tint while the kitchen works. A polite live region: a change is announced.
 */
export function StatusPill({ status, className, children, ...props }: StatusPillProps) {
  return (
    <span
      role="status"
      data-status-pill
      data-status={status}
      className={cn(
        "inline-flex h-7 max-w-full min-w-0 shrink items-center gap-2 rounded-chip px-3 text-body-sm font-medium whitespace-nowrap",
        PILL_TONE[status],
        className,
      )}
      {...props}
    >
      <StatusDot status={status} decorative />
      <span className="truncate">{children}</span>
    </span>
  );
}
