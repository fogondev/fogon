import type { HTMLAttributes } from "react";
import { cn } from "./lib/cn.ts";

/** The page's one title. */
export function PageTitle({ className, ...props }: HTMLAttributes<HTMLHeadingElement>) {
  return (
    <h1 className={cn("text-title font-semibold text-ink-foreground", className)} {...props} />
  );
}

/** A section's heading inside a page. */
export function SectionHeading({ className, ...props }: HTMLAttributes<HTMLHeadingElement>) {
  return (
    <h2 className={cn("text-body-lg font-semibold text-ink-foreground", className)} {...props} />
  );
}
