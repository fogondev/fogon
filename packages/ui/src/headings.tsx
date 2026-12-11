import type { HTMLAttributes } from "react";
import { cn } from "./lib/cn.ts";

/** The page's one title. Screens set it through `PageHeader`, which brings its spacing. */
export function PageTitle({ className, ...props }: HTMLAttributes<HTMLHeadingElement>) {
  return (
    <h1
      className={cn(
        "text-title leading-7 font-semibold tracking-[-0.01em] text-ink-foreground",
        className,
      )}
      {...props}
    />
  );
}

/** A section's heading inside a page. Screens set it through `Section`, which brings its spacing. */
export function SectionHeading({ className, ...props }: HTMLAttributes<HTMLHeadingElement>) {
  return (
    <h2
      className={cn("text-body-lg leading-6 font-semibold text-ink-foreground", className)}
      {...props}
    />
  );
}
