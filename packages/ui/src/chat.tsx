import type { ButtonHTMLAttributes, HTMLAttributes } from "react";
import { cn } from "./lib/cn.ts";
import { HEIGHT } from "./lib/size.ts";

export interface BubbleProps extends HTMLAttributes<HTMLDivElement> {}

/**
 * What the human said, in the chat's bubble: the bubble fill, Andrew's shape (16 16 4 16, the tail at the bottom
 * right, toward the person), the message size of the thread. Everyone else's messages stay plain text beside their
 * avatar, so the two read apart without loud color.
 */
export function Bubble({ className, ...props }: BubbleProps) {
  return (
    <div
      data-bubble
      className={cn(
        "flex min-w-0 flex-col gap-2 rounded-card rounded-br-sm bg-surface-bubble px-4 py-3 text-body-lg leading-relaxed text-ink-foreground",
        className,
      )}
      {...props}
    />
  );
}

const PILL =
  "inline-flex shrink-0 items-center justify-center rounded-full border whitespace-nowrap transition-colors duration-150 disabled:pointer-events-none disabled:border-surface-border disabled:bg-transparent disabled:text-ink-faint";

export interface AnswerOptionProps extends ButtonHTMLAttributes<HTMLButtonElement> {}

/**
 * One answer the Chief of Staff offers, tinted with the fire (Andrew's option pill): Flame edge, Flame tint, the
 * highlight ink. It answers a question in a single click, so it is warmer than a quick reply and calmer than the
 * view's primary.
 */
export function AnswerOption({ className, type = "button", ...props }: AnswerOptionProps) {
  return (
    <button
      type={type}
      className={cn(
        PILL,
        HEIGHT.default,
        "border-fire-flame bg-fire-tint px-3.5 text-body font-semibold text-fire-highlight hover:bg-fire-flame/20",
        className,
      )}
      {...props}
    />
  );
}

export interface QuickReplyProps extends ButtonHTMLAttributes<HTMLButtonElement> {}

/** A reply ready to send, over the composer: a quiet outline pill that fills under the pointer. */
export function QuickReply({ className, type = "button", ...props }: QuickReplyProps) {
  return (
    <button
      type={type}
      className={cn(
        PILL,
        HEIGHT.sm,
        "border-line-control bg-transparent px-3 text-body-sm font-medium text-ink-muted hover:bg-surface-raised hover:text-ink-foreground",
        className,
      )}
      {...props}
    />
  );
}
