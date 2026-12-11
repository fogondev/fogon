import { Ellipsis } from "lucide-react";
import { DropdownMenu } from "radix-ui";
import type { ReactNode } from "react";
import { IconButton } from "./button.tsx";
import { Kbd } from "./kbd.tsx";
import type { ControlSize } from "./lib/size.ts";

/** One entry of a {@link Menu}: an action, or a separator between groups. */
export type MenuItem =
  | {
      type?: "item";
      label: string;
      onSelect?: () => void;
      /** A 16 px Lucide icon (decorative). */
      icon?: ReactNode;
      /** The keys of its shortcut, shown at the right. */
      shortcut?: readonly string[];
      disabled?: boolean;
    }
  | { type: "separator" };

/** Props of {@link Menu}. */
export interface MenuProps {
  /** The trigger's accessible name ("More actions for FOGO-2"). */
  label: string;
  items: readonly MenuItem[];
  /** Your own trigger (it must accept a ref); an ellipsis icon button by default. */
  trigger?: ReactNode;
  /** The default trigger's size: `xs` in rows, `sm` in headers. */
  size?: ControlSize;
  align?: "start" | "center" | "end";
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
}

/**
 * Overflow actions behind one button (a row's "…", a header's "…"). Arrow keys move, Enter picks, Escape closes.
 * A destructive action opens a confirm dialog; it is not styled destructive here.
 */
export function Menu({
  label,
  items,
  trigger,
  size = "sm",
  align = "end",
  open,
  defaultOpen,
  onOpenChange,
}: MenuProps) {
  return (
    <DropdownMenu.Root open={open} defaultOpen={defaultOpen} onOpenChange={onOpenChange}>
      <DropdownMenu.Trigger asChild>
        {trigger ?? (
          <IconButton label={label} size={size}>
            <Ellipsis aria-hidden size={16} strokeWidth={1.75} />
          </IconButton>
        )}
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align={align}
          sideOffset={4}
          aria-label={label}
          className="fogon-pop z-(--fogon-z-popover) min-w-48 rounded-control border border-line-control bg-surface-raised p-1 text-ink-foreground shadow-overlay"
        >
          {items.map((item, index) =>
            item.type === "separator" ? (
              <DropdownMenu.Separator
                // biome-ignore lint/suspicious/noArrayIndexKey: separators have no identity.
                key={index}
                className="-mx-1 my-1 h-px bg-line-divider"
              />
            ) : (
              <DropdownMenu.Item
                key={item.label}
                disabled={item.disabled}
                onSelect={item.onSelect}
                className="flex h-(--fogon-control-height-default) cursor-default items-center gap-2.5 rounded-[calc(var(--fogon-radius-control)-4px)] px-2.5 text-body outline-none select-none data-[disabled]:text-ink-quiet data-[highlighted]:bg-surface-border"
              >
                {item.icon !== undefined && (
                  <span className="flex shrink-0 text-ink-muted">{item.icon}</span>
                )}
                <span className="min-w-0 flex-1 truncate">{item.label}</span>
                {item.shortcut !== undefined && <Kbd keys={item.shortcut} className="ml-4" />}
              </DropdownMenu.Item>
            ),
          )}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
