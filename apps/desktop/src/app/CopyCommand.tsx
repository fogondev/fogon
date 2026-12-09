import { Button } from "@fogon/ui";
import { useState } from "react";

/**
 * A fixed command with a Copy button. Only `command` (a constant of the app) is ever copied; the button shows
 * "Copied" for this row only.
 */
export function CopyCommand({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="flex items-center gap-2">
      <code className="rounded-control bg-surface-raised px-3 py-1 font-mono break-all">
        {command}
      </code>
      <Button
        size="sm"
        onClick={() => {
          void navigator.clipboard.writeText(command).then(() => setCopied(true));
        }}
      >
        {copied ? "Copied" : "Copy"}
      </Button>
    </div>
  );
}
