import { X } from "lucide-react";
import { Dialog as Primitive } from "radix-ui";
import { type ReactNode, useEffect, useId, useRef } from "react";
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
  /**
   * What the 64 px bar shows instead of the title and description, when the body opens with the thing itself (an
   * issue's paper ticket): its status, say. The title stays the sheet's accessible name, for screen readers only.
   */
  bar?: ReactNode;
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

function CloseButton(props: { onClick?: () => void }) {
  return (
    <IconButton label="Close" size="sm" {...props}>
      <X aria-hidden size={16} strokeWidth={1.75} />
    </IconButton>
  );
}

/** The header a sheet and a side panel share: title and description, actions, then close. */
function PanelHeader({
  title,
  description,
  bar,
  actions,
  close,
}: {
  title: ReactNode;
  description: ReactNode;
  bar?: ReactNode;
  actions: ReactNode;
  close: ReactNode;
}) {
  return (
    // As tall as the page's bar (64 px, a hairline under it), so beside a page the two edges run as one line.
    <header
      data-panel-header
      className="flex min-h-(--fogon-header-height) shrink-0 items-center gap-3 border-b border-line-divider px-5 py-3"
    >
      {bar === undefined ? (
        <div className="flex min-w-0 flex-1 flex-col justify-center">
          {title}
          {description}
        </div>
      ) : (
        // The body draws the title (the paper ticket); the heading stays here for screen readers.
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <div className="sr-only">
            {title}
            {description}
          </div>
          {bar}
        </div>
      )}
      {(actions !== undefined || close !== undefined) && (
        <div className="flex h-(--fogon-control-height-lg) shrink-0 items-center gap-2">
          {actions}
          {close}
        </div>
      )}
    </header>
  );
}

/** The scrolling body and the optional footer a sheet and a side panel share. */
function PanelBody({ footer, children }: { footer: ReactNode; children: ReactNode }) {
  return (
    <>
      <div className="min-h-0 flex-1 overflow-y-auto p-5">{children}</div>
      {footer !== undefined && (
        <footer className="flex shrink-0 justify-end gap-2 border-t border-line-divider px-5 py-3">
          {footer}
        </footer>
      )}
    </>
  );
}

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
  bar,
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
            "fogon-sheet fixed inset-y-0 right-0 z-(--fogon-z-sheet) flex w-full flex-col border-l border-line-divider bg-surface-aside text-ink-foreground shadow-dialog focus-visible:outline-none",
            WIDTH[width],
            className,
          )}
        >
          <PanelHeader
            title={
              <Primitive.Title className="line-clamp-2 text-body-lg leading-6 font-bold">
                {title}
              </Primitive.Title>
            }
            description={
              description !== undefined && (
                <Primitive.Description className="truncate text-body-sm text-ink-muted">
                  {description}
                </Primitive.Description>
              )
            }
            bar={bar}
            actions={actions}
            close={
              <Primitive.Close asChild>
                <CloseButton />
              </Primitive.Close>
            }
          />
          <PanelBody footer={footer}>{children}</PanelBody>
        </Primitive.Content>
      </Primitive.Portal>
    </Primitive.Root>
  );
}

/** Props of {@link SidePanel}. */
export interface SidePanelProps {
  /** The panel's accessible name (the issue's key). */
  label: string;
  title: ReactNode;
  /** One line under the title. */
  description?: ReactNode;
  /** What the bar shows instead of the title, when the body opens with the thing itself (see {@link Sheet}). */
  bar?: ReactNode;
  /** The header's actions, before the close button. */
  actions?: ReactNode;
  /** A row of buttons at the bottom that stays in view. */
  footer?: ReactNode;
  onClose: () => void;
  /** `default` 380 px (420 px on a wide window), `wide` 560 px. */
  width?: "default" | "wide";
  children?: ReactNode;
  className?: string;
}

const DOCKED_WIDTH = {
  default: "w-[23.75rem] wide:w-[26.25rem]",
  wide: "w-[35rem]",
} as const;

/**
 * The docked form of {@link Sheet}: a detail beside its list on a wide window, with the sheet's header and body, in
 * the layout instead of over it, so the list stays usable (pick another row and the panel follows). Below 1100 px
 * a screen shows the same detail in a `Sheet`. Escape closes it unless something above it (a select, a dialog)
 * took the key first.
 */
export function SidePanel({
  label,
  title,
  description,
  bar,
  actions,
  footer,
  onClose,
  width = "default",
  children,
  className,
}: SidePanelProps) {
  const descriptionId = useId();
  const close = useRef(onClose);
  close.current = onClose;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // Radix layers (select, menu, dialog) mark the Esc they handle; the panel only takes the rest.
      if (event.key === "Escape" && !event.defaultPrevented) {
        close.current();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  return (
    <section
      aria-label={label}
      aria-describedby={description === undefined ? undefined : descriptionId}
      className={cn(
        "fogon-panel flex h-full shrink-0 flex-col border-l border-line-divider bg-surface-aside",
        DOCKED_WIDTH[width],
        className,
      )}
    >
      <PanelHeader
        title={<h2 className="line-clamp-2 text-body-lg leading-6 font-bold">{title}</h2>}
        description={
          description !== undefined && (
            <p id={descriptionId} className="truncate text-body-sm text-ink-muted">
              {description}
            </p>
          )
        }
        bar={bar}
        actions={actions}
        close={<CloseButton onClick={onClose} />}
      />
      <PanelBody footer={footer}>{children}</PanelBody>
    </section>
  );
}
