import { Button, Kbd, Textarea } from "@fogon/ui";
import { type FormEvent, type KeyboardEvent, useLayoutEffect, useRef, useState } from "react";

/**
 * The message box (Andrew's composer): the field in the well and Send beside it, the keys under them. Enter sends,
 * Shift+Enter adds a line; the text stays when the send fails. The field grows with the text up to a cap, then
 * scrolls inside.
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
    <form onSubmit={onSubmit} aria-busy={busy} className="flex flex-col gap-2">
      <div className="flex items-end gap-2.5">
        {/* Focused, the field's edge turns primary at 1 px with a soft ring: a 2 px outline on a field this large
            was the heaviest line on the screen. */}
        <div className="flex min-w-0 flex-1 rounded-card border border-line-control bg-surface-well transition-colors hover:border-ink-quiet has-[textarea:disabled]:bg-surface-raised has-[textarea:focus-visible]:border-focus has-[textarea:focus-visible]:ring-3 has-[textarea:focus-visible]:ring-focus/15">
          <Textarea
            ref={field}
            aria-label="Message"
            size="default"
            placeholder="Describe what you want, like you would to a lead…"
            maxLength={8000}
            rows={1}
            value={text}
            disabled={disabled}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={onKeyDown}
            className="max-h-60 resize-none overflow-y-auto border-0 bg-transparent px-4 py-3 text-body-lg hover:border-0 focus-visible:outline-none"
          />
        </div>
        <Button type="submit" variant="primary" size="xl" disabled={blocked || empty}>
          {busy ? "Sending…" : "Send"}
        </Button>
      </div>
      {/* The key caps are nested <kbd>s, which the browser draws in monospace; they stay in the UI face. */}
      <p className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 pl-1 text-label text-ink-faint">
        <Kbd keys={["Enter"]} />
        <span>to send,</span>
        <Kbd keys={["Shift", "Enter"]} label="Shift Enter" />
        <span>for a new line</span>
      </p>
    </form>
  );
}
