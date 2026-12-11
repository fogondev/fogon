import { ChevronRight } from "lucide-react";
import { Collapsible } from "radix-ui";
import type { ReactNode } from "react";
import { cn } from "./lib/cn.ts";

/** Props of {@link Disclosure}. */
export interface DisclosureProps {
  /** What is behind it ("Advanced"). */
  title: ReactNode;
  /** One muted line after the title, visible while it is closed (what is inside). */
  description?: ReactNode;
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  children: ReactNode;
  className?: string;
}

/**
 * Rarely used content behind one button (never a native `<details>`): a chevron that turns, and the content that
 * opens with a short height animation (none under reduced motion).
 */
export function Disclosure({
  title,
  description,
  open,
  defaultOpen,
  onOpenChange,
  children,
  className,
}: DisclosureProps) {
  return (
    <Collapsible.Root
      open={open}
      defaultOpen={defaultOpen}
      onOpenChange={onOpenChange}
      className={cn("flex min-w-0 flex-col", className)}
    >
      <Collapsible.Trigger className="group/disclosure -mx-1 inline-flex h-8 max-w-full items-center gap-1.5 self-start rounded-control px-1 text-body-sm font-medium text-ink-muted transition-colors hover:text-ink-foreground data-[state=open]:text-ink-foreground">
        <ChevronRight
          aria-hidden
          size={16}
          strokeWidth={1.75}
          className="shrink-0 text-ink-faint transition-transform duration-150 group-data-[state=open]/disclosure:rotate-90"
        />
        <span className="truncate">{title}</span>
        {description !== undefined && (
          <span className="truncate font-normal text-ink-faint">{description}</span>
        )}
      </Collapsible.Trigger>
      <Collapsible.Content className="fogon-collapsible overflow-hidden">
        <div className="pt-2 pl-6">{children}</div>
      </Collapsible.Content>
    </Collapsible.Root>
  );
}
