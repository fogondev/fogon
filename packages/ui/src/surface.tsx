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
  tone?: ChipTone;
}

/** A short label or filter. */
export function Chip({ tone = "neutral", className, ...props }: ChipProps) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1 rounded-chip border px-2 py-0.5 text-label",
        TONES[tone],
        className,
      )}
      {...props}
    />
  );
}

/** A card groups related content. Do not nest a card in a card. */
export function Card({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      className={cn(
        "rounded-card border border-surface-border bg-surface-card p-4 text-ink-foreground",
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
      className={cn("animate-pulse rounded-control bg-surface-raised", className)}
      {...props}
    />
  );
}
