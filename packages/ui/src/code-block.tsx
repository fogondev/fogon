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
  /** Number the lines (`01`, `02`… in quiet ink, out of the selection): a recipe, a log. Uses `code`, not `children`. */
  lineNumbers?: boolean;
  className?: string;
}

/**
 * Several lines of code or a file's text, shown as they are (a fenced block in the chat, a recipe, a generated
 * config, a log): mono, in the well (the darkest surface), with optional line numbers and a copy button. For one
 * command to copy, `CodeSnippet`.
 */
export function CodeBlock({
  code,
  children,
  wrap = false,
  height = "auto",
  copy = false,
  copyLabel = "Copy",
  lineNumbers = false,
  className,
}: CodeBlockProps) {
  const lines = code.split("\n");
  const digits = Math.max(2, String(lines.length).length);
  return (
    <div className={cn("relative min-w-0", className)}>
      <pre
        className={cn(
          "min-w-0 overflow-x-auto rounded-control border border-surface-border bg-surface-well px-4 py-3 font-mono text-body-sm leading-6 text-ink-foreground",
          wrap ? "whitespace-pre-wrap wrap-anywhere" : "whitespace-pre",
          height === "bounded" && "max-h-96 overflow-y-auto",
          copy && "pr-10",
        )}
      >
        {lineNumbers ? (
          <code className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4">
            {lines.map((line, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: a line is its position in the text.
              <span key={index} className="contents">
                <span
                  data-line-number
                  aria-hidden="true"
                  className="text-right text-ink-quiet tabular-nums select-none"
                >
                  {String(index + 1).padStart(digits, "0")}
                </span>
                <span>{line === "" ? " " : line}</span>
              </span>
            ))}
          </code>
        ) : (
          <code>{children ?? code}</code>
        )}
      </pre>
      {copy && (
        <div className="absolute top-1 right-1">
          <CopyButton text={code} label={copyLabel} size="xs" />
        </div>
      )}
    </div>
  );
}
