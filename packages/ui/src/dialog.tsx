import { X } from "lucide-react";
import { Dialog as Primitive } from "radix-ui";
import type { ComponentProps, ReactNode } from "react";
import { ConfirmScope, IconButton } from "./button.tsx";
import { cn } from "./lib/cn.ts";

/** The dialog root: controlled with `open`/`onOpenChange`, or uncontrolled with a `DialogTrigger`. */
export const Dialog = Primitive.Root;
/** The element that opens the dialog; pass `asChild` to use your own button. */
export const DialogTrigger = Primitive.Trigger;
/** The element that closes the dialog; pass `asChild` to use your own button. */
export const DialogClose = Primitive.Close;

/** Props of {@link DialogContent}. */
export interface DialogContentProps
  extends Omit<ComponentProps<typeof Primitive.Content>, "title" | "children"> {
  /** The dialog's name: the decision it asks for. Always required, it is what a screen reader announces. */
  title: ReactNode;
  /** A line that says what happens. */
  description?: ReactNode;
  /** The body: fields, then the footer buttons. */
  children?: ReactNode;
  /**
   * A confirm dialog: the destructive button inside it takes the destructive style, and nowhere else does.
   * Keep the cancel button first in the footer: the dialog focuses it when there is no field to fill.
   */
  confirm?: boolean;
}

// A field the human fills in: the dialog opens on the first one.
const FIELD =
  'input:not([type="hidden"]):not(:disabled), textarea:not(:disabled), [role="combobox"]:not([aria-disabled="true"])';
// The safe answer of a confirm dialog without fields: the footer's first button (Cancel).
const SAFE_ANSWER = "[data-dialog-footer] button:not(:disabled)";

/** The dialog's panel on its overlay. Traps focus, closes on Escape, returns focus to the trigger. */
export function DialogContent({
  title,
  description,
  children,
  confirm = false,
  className,
  onOpenAutoFocus,
  ...props
}: DialogContentProps) {
  return (
    <Primitive.Portal>
      <Primitive.Overlay className="fogon-overlay fixed inset-0 z-(--fogon-z-dialog) bg-surface-background/80" />
      <Primitive.Content
        // Without a description, say so: Radix would otherwise warn about a missing one.
        {...(description === undefined ? { "aria-describedby": undefined } : {})}
        // Open on the first field (a comment to write); a confirm dialog without one on Cancel; otherwise Radix's
        // first focusable element.
        onOpenAutoFocus={(event) => {
          onOpenAutoFocus?.(event);
          if (event.defaultPrevented) {
            return;
          }
          const content = event.currentTarget as HTMLElement | null;
          const start =
            content?.querySelector<HTMLElement>(FIELD) ??
            (confirm ? content?.querySelector<HTMLElement>(SAFE_ANSWER) : null);
          if (start !== null && start !== undefined) {
            event.preventDefault();
            start.focus();
          }
        }}
        className={cn(
          "fogon-dialog fixed top-1/2 left-1/2 z-(--fogon-z-dialog) w-[min(32rem,calc(100vw-2rem))] -translate-x-1/2 -translate-y-1/2 rounded-dialog border border-surface-border bg-surface-raised p-5 text-ink-foreground shadow-dialog",
          className,
        )}
        {...props}
      >
        <ConfirmScope.Provider value={confirm}>
          <div className="flex items-start justify-between gap-4">
            <Primitive.Title className="text-body-lg font-semibold">{title}</Primitive.Title>
            <Primitive.Close asChild>
              <IconButton label="Close" size="sm">
                <X aria-hidden size={16} strokeWidth={1.75} />
              </IconButton>
            </Primitive.Close>
          </div>
          {description === undefined ? null : (
            <Primitive.Description className="mt-1 text-body-sm text-ink-muted">
              {description}
            </Primitive.Description>
          )}
          <div className="mt-4">{children}</div>
        </ConfirmScope.Provider>
      </Primitive.Content>
    </Primitive.Portal>
  );
}

/** The row of buttons at the bottom of a dialog. */
export function DialogFooter({ className, ...props }: ComponentProps<"div">) {
  return (
    <div data-dialog-footer className={cn("mt-5 flex justify-end gap-2", className)} {...props} />
  );
}
