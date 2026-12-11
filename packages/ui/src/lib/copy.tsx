import { Check, Copy } from "lucide-react";
import { useEffect, useState } from "react";
import { IconButton } from "../button.tsx";
import type { ControlSize } from "./size.ts";

/** How long the button says "Copied". */
const COPIED_MS = 1_600;

/**
 * A copy button for `text`: it turns into a check for a moment and a screen reader hears "Copied" (the status line
 * is part of what it draws).
 */
export function CopyButton({
  text,
  label = "Copy",
  size = "sm",
  onCopy,
  className,
}: {
  text: string;
  label?: string;
  size?: ControlSize;
  onCopy?: () => void;
  className?: string;
}) {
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
      await navigator.clipboard.writeText(text);
    } catch {
      // No clipboard (an insecure context): the text stays selectable.
      return;
    }
    setCopied(true);
    onCopy?.();
  };

  return (
    <>
      <IconButton
        label={copied ? "Copied" : label}
        size={size}
        onClick={copy}
        className={className}
      >
        {copied ? (
          <Check aria-hidden size={16} strokeWidth={1.75} className="text-status-success" />
        ) : (
          <Copy aria-hidden size={16} strokeWidth={1.75} />
        )}
      </IconButton>
      <span role="status" className="sr-only">
        {copied ? "Copied" : ""}
      </span>
    </>
  );
}
