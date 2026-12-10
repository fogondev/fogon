import { cn } from "./lib/cn.ts";

/** Props of {@link PathText}. */
export interface PathTextProps {
  /** A file path (`site/src/components/Hero.astro`). */
  path: string;
  /** Size and color (`text-label text-ink-muted`); the font is mono already. */
  className?: string;
}

/**
 * A path in mono, cut from the start when it does not fit, so its file name stays in view
 * (`…/components/Hero.astro`). Right-to-left puts the ellipsis first; the inner `code` keeps the path's order.
 */
export function PathText({ path, className }: PathTextProps) {
  return (
    <span dir="rtl" className={cn("block min-w-0 truncate text-left", className)}>
      <code dir="ltr" className="font-mono">
        {path}
      </code>
    </span>
  );
}
