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
   * `sm` (20 px) for counts and meta beside a title; `default` (24 px) for labels and filters. Proportional figures
   * even inside a tabular row: in Inter tabular figures widen the hyphen too (`claude-code` read `claude - code`).
   */
  size?: "sm" | "default";
}

const CHIP_SIZE = {
  sm: "h-5 px-1.5 text-label",
  default: "h-6 px-2 text-body-sm",
} as const;

/** A short label or filter. It never wraps inside itself and never shrinks (`claude-code` stays one word). */
export function Chip({ tone = "neutral", size = "default", className, ...props }: ChipProps) {
  return (
    <span
      className={cn(
        "inline-flex shrink-0 items-center gap-1 rounded-chip border whitespace-nowrap normal-nums",
        CHIP_SIZE[size],
        TONES[tone],
        className,
      )}
      {...props}
    />
  );
}

/** The tag tones: `neutral`, `hot` (what can write: the fire's tint and edge), `perspective` (a perspective's tint and edge). */
export type TagTone = "neutral" | "hot" | "perspective";

/** Every tag tone, in the order the gallery shows them. */
export const TAG_TONES: readonly TagTone[] = ["neutral", "hot", "perspective"];

/** The perspectives a `perspective` tag can wear (`--fogon-color-perspective-*`); an unknown one reads neutral. */
type TagPerspective =
  | "agent"
  | "security"
  | "architecture"
  | "infra"
  | "frontend"
  | "backend"
  | "qa";

// Static class names per perspective, so Tailwind finds them: the colour at 10 % for the fill, 28 % for the edge.
const TAG_PERSPECTIVE: Record<TagPerspective, string> = {
  agent: "border-perspective-agent/28 bg-perspective-agent/10 text-perspective-agent",
  security: "border-perspective-security/28 bg-perspective-security/10 text-perspective-security",
  architecture:
    "border-perspective-architecture/28 bg-perspective-architecture/10 text-perspective-architecture",
  infra: "border-perspective-infra/28 bg-perspective-infra/10 text-perspective-infra",
  frontend: "border-perspective-frontend/28 bg-perspective-frontend/10 text-perspective-frontend",
  backend: "border-perspective-backend/28 bg-perspective-backend/10 text-perspective-backend",
  qa: "border-perspective-qa/28 bg-perspective-qa/10 text-perspective-qa",
};

const TAG_NEUTRAL = "border-surface-border bg-surface-card text-ink-foreground";

/** Props of {@link Tag}. */
export interface TagProps extends HTMLAttributes<HTMLSpanElement> {
  tone?: TagTone;
  /** With `tone="perspective"`: the perspective, whose colour the tag wears. */
  perspective?: string;
}

/**
 * A mono chip for a path, a glob, a command or a key: the reference's chip (radius 8, padding 6 × 10, mono 12 px).
 * It never wraps or shrinks. Words that are not code are a `Chip`; a state is a `StatusBadge`.
 */
export function Tag({ tone = "neutral", perspective, className, ...props }: TagProps) {
  const look =
    tone === "hot"
      ? "border-line-hot bg-fire-tint text-fire-highlight"
      : tone === "perspective"
        ? (TAG_PERSPECTIVE[perspective as TagPerspective] ?? TAG_NEUTRAL)
        : TAG_NEUTRAL;
  return (
    <span
      className={cn(
        "inline-flex h-7 shrink-0 items-center rounded-tag border px-2.5 font-mono text-label whitespace-nowrap",
        look,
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

/** A card's look: `card` (radius 16) groups content; `panel` (radius 18) is a grid card or an aside's card. */
export type CardVariant = "card" | "panel";

/** Props of {@link Card}. */
export interface CardProps extends HTMLAttributes<HTMLDivElement> {
  padding?: CardPadding;
  variant?: CardVariant;
  /** The picked one of a grid of panels (the station being watched): the raised fill and a Flame edge. */
  selected?: boolean;
}

/**
 * A flat container that groups related content (a list, a table, a form). Not one per list item, and never
 * nested in another card. `panel` is the reference's grid card (a burner, a station on the line, the pass).
 */
export function Card({
  padding = "md",
  variant = "card",
  selected = false,
  className,
  ...props
}: CardProps) {
  return (
    <div
      data-selected={selected ? "true" : undefined}
      className={cn(
        "border text-ink-foreground",
        variant === "panel" ? "rounded-panel" : "rounded-card",
        selected ? "border-primary bg-surface-raised" : "border-surface-border bg-surface-card",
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
