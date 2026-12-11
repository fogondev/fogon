import type { ReactNode } from "react";
import { cn } from "./lib/cn.ts";
import { CopyButton } from "./lib/copy.tsx";

/** Props of {@link CodeBlock}. */
export interface CodeBlockProps {
  /** The code, as it is: what the block shows, and what its copy button copies. */
  code: string;
  /** Drawn instead of `code` (the same text with its links, say); `code` is still what is copied. */
  children?: ReactNode;
  /** Wrap long lines (prose-like text, a chat's narrow column); by default a long line scrolls sideways. */
  wrap?: boolean;
  /** `auto` (default) grows with the code; `bounded` scrolls inside 24rem (a whole file on a detail page). */
  height?: "auto" | "bounded";
  /** Show a copy button in the corner. */
  copy?: boolean;
  /** The copy button's name ("Copy", "Copy the recipe"). */
  copyLabel?: string;
  className?: string;
}

/**
 * Several lines of code or a file's text, shown as they are (a fenced block in the chat, a recipe, a generated
 * config): mono, on the field surface, with an optional copy button. For one command to copy, `CodeSnippet`.
 */
export function CodeBlock({
  code,
  children,
  wrap = false,
  height = "auto",
  copy = false,
  copyLabel = "Copy",
  className,
}: CodeBlockProps) {
  return (
    <div className={cn("relative min-w-0", className)}>
      <pre
        className={cn(
          "min-w-0 overflow-x-auto rounded-control border border-surface-border bg-surface-sidebar px-3 py-2 font-mono text-body-sm leading-5 text-ink-foreground",
          wrap ? "whitespace-pre-wrap wrap-anywhere" : "whitespace-pre",
          height === "bounded" && "max-h-96 overflow-y-auto",
          copy && "pr-10",
        )}
      >
        <code>{children ?? code}</code>
      </pre>
      {copy && (
        <div className="absolute top-1 right-1">
          <CopyButton text={code} label={copyLabel} size="xs" />
        </div>
      )}
    </div>
  );
}
