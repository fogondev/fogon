import type { HTMLAttributes } from "react";
import { cn } from "./lib/cn.ts";

/** The page's one title. Screens set it through `PageHeader`, which brings its spacing. */
export function PageTitle({ className, ...props }: HTMLAttributes<HTMLHeadingElement>) {
  return (
    <h1
      className={cn("text-title leading-7 font-bold tracking-title text-ink-foreground", className)}
      {...props}
    />
  );
}

/**
 * A section's heading inside a page, as the reference's kicker: mono caps, 12 px, tracked, faint ("THE RAIL"). It
 * is the heading itself, never a label over another heading. Screens set it through `Section`.
 */
export function SectionHeading({ className, ...props }: HTMLAttributes<HTMLHeadingElement>) {
  return (
    <h2
      className={cn(
        "font-mono text-label leading-5 font-medium uppercase tracking-kicker text-ink-faint",
        className,
      )}
      {...props}
    />
  );
}
