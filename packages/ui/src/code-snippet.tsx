import { cn } from "./lib/cn.ts";
import { CopyButton } from "./lib/copy.tsx";

/** Props of {@link CodeSnippet}. */
export interface CodeSnippetProps {
  /** The command, one line. */
  code: string;
  /** The copy button's name ("Copy", "Copy the command"). */
  copyLabel?: string;
  /** Called after the command reached the clipboard. */
  onCopy?: () => void;
  className?: string;
}

/**
 * A command the human runs (`gh auth login`, `fogond`): mono text and its copy button inside one field. The
 * button turns into a check for a moment and a screen reader hears "Copied". For several lines, {@link CodeBlock}.
 */
export function CodeSnippet({ code, copyLabel = "Copy", onCopy, className }: CodeSnippetProps) {
  return (
    <div
      className={cn(
        "flex h-(--fogon-control-height-default) min-w-0 max-w-full items-center gap-1 rounded-control border border-surface-border bg-surface-sidebar pr-0.5 pl-3",
        className,
      )}
    >
      <code className="min-w-0 flex-1 truncate font-mono text-body-sm text-ink-foreground select-all">
        {code}
      </code>
      <CopyButton text={code} label={copyLabel} onCopy={onCopy} />
    </div>
  );
}
