import { Check, Copy } from "lucide-react";
import { useEffect, useState } from "react";
import { IconButton } from "./button.tsx";
import { cn } from "./lib/cn.ts";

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

/** How long the button says "Copied". */
const COPIED_MS = 1_600;

/**
 * A command the human runs (`gh auth login`, `fogond`): mono text and its copy button inside one field. The
 * button turns into a check for a moment and a screen reader hears "Copied".
 */
export function CodeSnippet({ code, copyLabel = "Copy", onCopy, className }: CodeSnippetProps) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) {
      return;
    }
    const id = setTimeout(() => setCopied(false), COPIED_MS);
    return () => clearTimeout(id);
  }, [copied]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(code);
    } catch {
      // No clipboard (an insecure context): the command stays selectable.
      return;
    }
    setCopied(true);
    onCopy?.();
  };

  return (
    <div
      className={cn(
        "flex h-(--fogon-control-height-default) min-w-0 max-w-full items-center gap-1 rounded-control border border-surface-border bg-surface-sidebar pr-0.5 pl-3",
        className,
      )}
    >
      <code className="min-w-0 flex-1 truncate font-mono text-label text-ink-foreground select-all">
        {code}
      </code>
      <IconButton label={copied ? "Copied" : copyLabel} size="sm" onClick={copy}>
        {copied ? (
          <Check aria-hidden size={16} strokeWidth={1.75} className="text-status-success" />
        ) : (
          <Copy aria-hidden size={16} strokeWidth={1.75} />
        )}
      </IconButton>
      <span role="status" className="sr-only">
        {copied ? "Copied" : ""}
      </span>
    </div>
  );
}
