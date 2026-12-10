import type { ReactNode } from "react";

/**
 * A file's text shown as it is (a recipe, a generated config): mono, on the sidebar surface, scrolling inside a
 * fixed height. `CodeSnippet` is for one command to copy; this is for a whole file to read.
 */
export function CodeBlock({ wrap = false, children }: { wrap?: boolean; children: ReactNode }) {
  return (
    <pre
      className={`max-h-96 min-w-0 overflow-auto rounded-card border border-surface-border bg-surface-sidebar p-3 font-mono text-label leading-5 text-ink-foreground ${
        wrap ? "break-words whitespace-pre-wrap" : "whitespace-pre"
      }`}
    >
      {children}
    </pre>
  );
}
