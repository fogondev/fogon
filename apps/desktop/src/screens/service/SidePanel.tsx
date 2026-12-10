import { IconButton, SectionHeading } from "@fogon/ui";
import { X } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef } from "react";

/** Props of {@link SidePanel}. */
export interface SidePanelProps {
  /** The panel's accessible name (the issue's key). */
  label: string;
  title: ReactNode;
  /** One line under the title. */
  description?: ReactNode;
  onClose: () => void;
  children?: ReactNode;
}

/**
 * A detail docked beside its list on a wide window: the `Sheet`'s header, body and width, but in the layout instead
 * of over it, so the list stays usable (pick another row and the panel follows). Esc closes it unless something
 * above it (a select, a dialog) took the key first.
 *
 * Local to Service until a second screen needs it; it belongs in `@fogon/ui` as the Sheet's docked form.
 */
export function SidePanel({ label, title, description, onClose, children }: SidePanelProps) {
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
      className="flex h-full w-[23.75rem] shrink-0 flex-col border-l border-surface-border bg-surface-background wide:w-[26.25rem]"
    >
      <header className="flex min-h-(--fogon-header-height) shrink-0 items-center gap-3 border-b border-surface-border px-4 py-2">
        <div className="min-w-0 flex-1">
          <SectionHeading className="truncate">{title}</SectionHeading>
          {description === undefined ? null : (
            <p id={descriptionId} className="truncate text-body-sm text-ink-muted">
              {description}
            </p>
          )}
        </div>
        <IconButton label="Close" size="sm" onClick={onClose}>
          <X aria-hidden size={16} strokeWidth={1.75} />
        </IconButton>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto p-4">{children}</div>
    </section>
  );
}
