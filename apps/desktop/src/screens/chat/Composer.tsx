import { IconButton, Kbd, Textarea } from "@fogon/ui";
import { ArrowUp } from "lucide-react";
import { type FormEvent, type KeyboardEvent, useLayoutEffect, useRef, useState } from "react";

/**
 * The message box. Enter sends, Shift+Enter adds a line; the text stays when the send fails. One surface holds the
 * text and its actions; it grows with the text up to a cap, then scrolls inside.
 */
export function Composer({
  onSend,
  busy,
  disabled,
}: {
  /** Resolves true when the message was sent (the box then clears). */
  onSend: (text: string) => Promise<boolean>;
  busy: boolean;
  disabled: boolean;
}) {
  const [text, setText] = useState("");
  const field = useRef<HTMLTextAreaElement>(null);
  const blocked = disabled || busy;
  const empty = text.trim() === "";

  // Grow with the text: the height of what is written, capped by the field's max height (then it scrolls).
  // biome-ignore lint/correctness/useExhaustiveDependencies: the height follows the text
  useLayoutEffect(() => {
    const el = field.current;
    if (el === null) {
      return;
    }
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);

  async function submit() {
    if (blocked || empty) {
      return;
    }
    if (await onSend(text.trim())) {
      setText("");
    }
  }

  function onSubmit(event: FormEvent) {
    event.preventDefault();
    void submit();
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void submit();
    }
  }

  return (
    // Focused, the border turns primary at 1 px with a soft ring: a field this large under a 2 px outline was the
    // heaviest line on the screen, heavier than the one primary button.
    <form
      onSubmit={onSubmit}
      aria-busy={busy}
      className="flex flex-col rounded-card border border-surface-border bg-surface-card shadow-raised transition-colors hover:border-ink-quiet has-[textarea:disabled]:bg-surface-raised has-[textarea:focus-visible]:border-primary has-[textarea:focus-visible]:ring-3 has-[textarea:focus-visible]:ring-primary/15"
    >
      <Textarea
        ref={field}
        aria-label="Message"
        size="default"
        placeholder="Tell the Chief of Staff what you need"
        maxLength={8000}
        rows={1}
        value={text}
        disabled={disabled}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={onKeyDown}
        className="max-h-60 resize-none overflow-y-auto border-0 bg-transparent px-4 pt-3 hover:border-0 focus-visible:outline-none"
      />
      <div className="flex items-center justify-between gap-3 py-2 pr-2 pl-4">
        {/* The key caps are nested <kbd>s, which the browser draws in monospace; they stay in the UI face. */}
        <p className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 text-caption text-ink-faint">
          <Kbd keys={["Enter"]} />
          <span>to send,</span>
          <Kbd keys={["Shift", "Enter"]} label="Shift Enter" />
          <span>for a new line</span>
        </p>
        <IconButton
          type="submit"
          variant="primary"
          size="sm"
          label={busy ? "Sending…" : "Send"}
          disabled={blocked || empty}
        >
          <ArrowUp aria-hidden size={16} strokeWidth={1.75} />
        </IconButton>
      </div>
    </form>
  );
}
