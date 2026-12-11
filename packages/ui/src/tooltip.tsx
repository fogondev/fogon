import { Tooltip as Primitive } from "radix-ui";
import type { ComponentProps, ReactNode } from "react";
import { cn } from "./lib/cn.ts";

/** Wrap the app (or a screen) once; it sets the delay shared by every tooltip. */
export function TooltipProvider(props: ComponentProps<typeof Primitive.Provider>) {
  return <Primitive.Provider delayDuration={300} {...props} />;
}

/** Props of {@link Tooltip}. */
export interface TooltipProps {
  /** The short text. A tooltip never holds the only copy of something the human needs. */
  content: ReactNode;
  /** The element that is described; it must accept a ref (a button does). */
  children: ReactNode;
  side?: ComponentProps<typeof Primitive.Content>["side"];
  /** Open on mount: for the gallery and tests. */
  defaultOpen?: boolean;
}

/** A short hint on hover or focus. */
export function Tooltip({ content, children, side = "top", defaultOpen }: TooltipProps) {
  return (
    <Primitive.Root defaultOpen={defaultOpen}>
      <Primitive.Trigger asChild>{children}</Primitive.Trigger>
      <Primitive.Portal>
        <Primitive.Content
          side={side}
          sideOffset={6}
          className={cn(
            "fogon-fade z-(--fogon-z-tooltip) rounded-control border border-surface-border bg-surface-raised px-2 py-1 text-body-sm text-ink-foreground shadow-raised",
          )}
        >
          {content}
        </Primitive.Content>
      </Primitive.Portal>
    </Primitive.Root>
  );
}
