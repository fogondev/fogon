import { Button, Textarea } from "@fogon/ui";
import { type FormEvent, type KeyboardEvent, useState } from "react";

/** The message box. Enter sends, Shift+Enter adds a line; the text stays when the send fails. */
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
  const blocked = disabled || busy;
  const empty = text.trim() === "";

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
    <form onSubmit={onSubmit} className="flex items-end gap-2">
      <Textarea
        aria-label="Message"
        placeholder="Tell the Chief of Staff what you need"
        maxLength={8000}
        rows={2}
        value={text}
        disabled={disabled}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={onKeyDown}
        className="flex-1 resize-none"
      />
      <Button type="submit" variant="primary" disabled={blocked || empty}>
        {busy ? "Sending…" : "Send"}
      </Button>
    </form>
  );
}
