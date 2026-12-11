import { Tabs as Primitive } from "radix-ui";
import type { ComponentProps } from "react";
import { cn } from "./lib/cn.ts";

/** Tabs switch between views of the same thing. Arrow keys move between triggers. */
export const Tabs = Primitive.Root;

/** Where a tab row sits: on its own (`default`) or as the last row of a `PageHeader` (`header`). */
export type TabsVariant = "default" | "header";

/** Props of {@link TabsList}. */
export interface TabsListProps extends ComponentProps<typeof Primitive.List> {
  /** `header`: in the page's bar, its bottom edge; the first tab's text on the page edge, wider gaps. */
  variant?: TabsVariant;
}

/** The row of tab triggers. */
export function TabsList({ variant = "default", className, ...props }: TabsListProps) {
  return (
    <Primitive.List
      data-variant={variant}
      className={cn(
        "group/tabs flex items-center",
        // In a page's bar the bar's hairline is the tabs' line; on its own the row draws one.
        variant === "header" ? "w-full gap-6" : "inline-flex gap-1 border-b border-line-divider",
        className,
      )}
      {...props}
    />
  );
}

/** One tab trigger. */
export function TabsTrigger({ className, ...props }: ComponentProps<typeof Primitive.Trigger>) {
  return (
    <Primitive.Trigger
      className={cn(
        "-mb-px inline-flex h-11 items-center gap-2 border-b-2 border-transparent px-3 text-body font-medium whitespace-nowrap text-ink-muted transition-colors hover:text-ink-foreground focus-visible:outline-offset-[-2px] disabled:pointer-events-none disabled:text-ink-quiet data-[state=active]:border-primary data-[state=active]:font-semibold data-[state=active]:text-ink-foreground group-data-[variant=header]/tabs:px-0",
        className,
      )}
      {...props}
    />
  );
}

/** The panel of one tab. */
export function TabsContent({ className, ...props }: ComponentProps<typeof Primitive.Content>) {
  return <Primitive.Content className={cn("pt-4", className)} {...props} />;
}
