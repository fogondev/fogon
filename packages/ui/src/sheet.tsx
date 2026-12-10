import { X } from "lucide-react";
import { Dialog as Primitive } from "radix-ui";
import type { ReactNode } from "react";
import { IconButton } from "./button.tsx";
import { cn } from "./lib/cn.ts";

/** The element that opens a sheet; pass `asChild` to use your own button. */
export const SheetTrigger = Primitive.Trigger;

/** Props of {@link Sheet}. */
export interface SheetProps {
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  /** The sheet's name (the issue, the station): what a screen reader announces. */
  title: ReactNode;
  /** One line under the title. */
  description?: ReactNode;
  /** The header's actions, before the close button (secondary buttons; at most one primary). */
  actions?: ReactNode;
  /** A row of buttons at the bottom that stays in view. */
  footer?: ReactNode;
  /**
   * `true` (default): an overlay dims the page and focus stays in the sheet. `false`: a side panel beside the page;
   * the page stays usable (pick another row) and only Escape or Close shut it.
   */
  modal?: boolean;
  /** `default` 420 px, `wide` 560 px; below 960 px of window the sheet takes the whole width. */
  width?: "default" | "wide";
  /** For a trigger placed elsewhere: `<Sheet trigger={<SheetTrigger asChild>…</SheetTrigger>}>`. */
  trigger?: ReactNode;
  children?: ReactNode;
  className?: string;
}

const WIDTH = {
  default: "medium:w-[26.25rem]",
  wide: "medium:w-[35rem]",
} as const;

/**
 * A panel from the right edge for a detail (an issue, a station) that keeps the list it came from: a dialog with a
 * header (title, actions, close), a scrolling body and an optional footer. Escape closes it.
 */
export function Sheet({
  open,
  defaultOpen,
  onOpenChange,
  title,
  description,
  actions,
  footer,
  modal = true,
  width = "default",
  trigger,
  children,
  className,
}: SheetProps) {
  return (
    <Primitive.Root open={open} defaultOpen={defaultOpen} onOpenChange={onOpenChange} modal={modal}>
      {trigger}
      <Primitive.Portal>
        {modal && (
          <Primitive.Overlay
            data-sheet-overlay
            className="fogon-overlay fixed inset-0 z-(--fogon-z-sheet) bg-surface-background/60"
          />
        )}
        <Primitive.Content
          {...(description === undefined ? { "aria-describedby": undefined } : {})}
          // Beside the page, a click on the page is the human picking something else, not closing the panel.
          onInteractOutside={modal ? undefined : (event) => event.preventDefault()}
          // Focus the panel, not its first button: the title is announced and no ring shows on an action.
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            (event.currentTarget as HTMLElement | null)?.focus();
          }}
          tabIndex={-1}
          className={cn(
            "fogon-sheet fixed inset-y-0 right-0 z-(--fogon-z-sheet) flex w-full flex-col border-l border-surface-border bg-surface-background text-ink-foreground shadow-dialog focus-visible:outline-none",
            WIDTH[width],
            className,
          )}
        >
          <header className="flex min-h-(--fogon-header-height) shrink-0 items-center gap-3 border-b border-surface-border px-4 py-2">
            <div className="min-w-0 flex-1">
              <Primitive.Title className="truncate text-body-lg font-semibold">
                {title}
              </Primitive.Title>
              {description !== undefined && (
                <Primitive.Description className="truncate text-body-sm text-ink-muted">
                  {description}
                </Primitive.Description>
              )}
            </div>
            {actions !== undefined && (
              <div className="flex shrink-0 items-center gap-2">{actions}</div>
            )}
            <Primitive.Close asChild>
              <IconButton label="Close" size="sm">
                <X aria-hidden size={16} strokeWidth={1.75} />
              </IconButton>
            </Primitive.Close>
          </header>
          <div className="min-h-0 flex-1 overflow-y-auto p-4">{children}</div>
          {footer !== undefined && (
            <footer className="flex shrink-0 justify-end gap-2 border-t border-surface-border px-4 py-3">
              {footer}
            </footer>
          )}
        </Primitive.Content>
      </Primitive.Portal>
    </Primitive.Root>
  );
}
