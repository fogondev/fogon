import { cn } from "./lib/cn.ts";

/** Props of {@link Kbd}. */
export interface KbdProps {
  /** The keys of the shortcut, in order: `["⌘", "K"]`, `["Esc"]`. */
  keys: readonly string[];
  /** How a screen reader says it ("Command K"), when the symbols would not read well. */
  label?: string;
  className?: string;
}

/** A keyboard shortcut hint: one key cap per key, quiet, at caption size (menus, tooltips, the composer). */
export function Kbd({ keys, label, className }: KbdProps) {
  return (
    <kbd
      aria-label={label}
      className={cn("inline-flex shrink-0 items-center gap-0.5 font-sans", className)}
    >
      {keys.map((key, index) => (
        <kbd
          // biome-ignore lint/suspicious/noArrayIndexKey: a shortcut is positional and can repeat a key.
          key={index}
          // The browser draws a <kbd> in monospace and an inner one does not inherit the outer's font.
          className="inline-grid h-5 min-w-5 place-items-center rounded-[calc(var(--fogon-radius-control)-2px)] border border-surface-border bg-surface-card px-1 font-sans text-caption leading-none font-medium text-ink-muted"
        >
          {key}
        </kbd>
      ))}
    </kbd>
  );
}
