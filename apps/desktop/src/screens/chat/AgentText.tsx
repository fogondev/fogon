import { CodeBlock, InlineCode } from "@fogon/ui";
import { SafeText } from "./SafeText.tsx";

/** A fenced block: three backticks, an optional language on the same line, the code, three backticks. */
const FENCE = /```[^\n`]*\n([\s\S]*?)\n?```/g;

/** Code between single backticks on one line. */
const TICKS = /`([^`\n]+)`/g;

/** A run of prose: `code` spans drawn as inline code, the rest as {@link SafeText} (its links included). */
function Prose({ text }: { text: string }) {
  const parts = text.split(TICKS);
  return (
    <span className="whitespace-pre-wrap wrap-anywhere">
      {parts.map((part, index) =>
        // Odd parts were between backticks: code, never a link.
        index % 2 === 1 ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: the parts are positional and never reorder.
          <InlineCode key={index} text={`\`${part}\``} />
        ) : part === "" ? null : (
          // biome-ignore lint/suspicious/noArrayIndexKey: the parts are positional and never reorder.
          <SafeText key={index} text={part} />
        ),
      )}
    </span>
  );
}

/**
 * The text of a message. It stays inert text (D58): fenced blocks and backtick spans only change how the text is
 * drawn (mono), nothing becomes markup, and links are still only `https:` addresses with their host shown.
 */
export function AgentText({ text }: { text: string }) {
  const blocks: { code: boolean; text: string }[] = [];
  let last = 0;
  for (const match of text.matchAll(FENCE)) {
    const start = match.index ?? 0;
    blocks.push({ code: false, text: text.slice(last, start) });
    blocks.push({ code: true, text: match[1] ?? "" });
    last = start + match[0].length;
  }
  blocks.push({ code: false, text: text.slice(last) });
  return (
    <div className="flex min-w-0 max-w-prose flex-col gap-2 text-body-lg leading-relaxed text-ink-foreground">
      {blocks.map((block, index) => {
        // The line breaks around a fence belong to the fence, not to the prose.
        const prose = block.code ? block.text : block.text.replace(/^\n+|\n+$/g, "");
        if (prose === "") {
          return null;
        }
        // biome-ignore-start lint/suspicious/noArrayIndexKey: the blocks are positional and never reorder.
        return block.code ? (
          // Wrapping, so a long line never pushes the thread wider.
          <CodeBlock key={index} code={prose} wrap />
        ) : (
          <p key={index} className="min-w-0">
            <Prose text={prose} />
          </p>
        );
        // biome-ignore-end lint/suspicious/noArrayIndexKey: the blocks are positional and never reorder.
      })}
    </div>
  );
}
