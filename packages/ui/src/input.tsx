import type { InputHTMLAttributes, ReactNode, Ref, TextareaHTMLAttributes } from "react";
import { cn } from "./lib/cn.ts";
import { type ControlSize, HEIGHT, MIN_HEIGHT, PADDING } from "./lib/size.ts";

// Andrew's fields: the control line on the page's own dark, so a field reads as a well on a card as on the page.
const FIELD =
  "w-full rounded-control border border-line-control bg-surface-background text-ink-foreground placeholder:text-ink-faint transition-colors duration-150 hover:border-ink-quiet focus-visible:outline-offset-0 aria-[invalid=true]:border-status-failed disabled:cursor-not-allowed disabled:bg-surface-raised disabled:text-ink-faint";

/** Props of {@link Input}. */
export interface InputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, "size"> {
  size?: ControlSize;
  /** Inside the field, before the text: a 16 px Lucide icon (decorative, `aria-hidden`). */
  leading?: ReactNode;
  /** Inside the field, after the text: a clear button, a hint, a unit. */
  trailing?: ReactNode;
  /** The class of the wrapper that holds the slots (its width, for one); `className` stays on the input. */
  fieldClassName?: string;
  ref?: Ref<HTMLInputElement>;
}

/**
 * A single-line text field. Pair it with a label and, on error, `aria-invalid` and a `FieldError`. With `leading`
 * or `trailing` it is wrapped in a field that places them inside its border.
 */
export function Input({
  size = "default",
  leading,
  trailing,
  fieldClassName,
  className,
  ...props
}: InputProps) {
  const input = (
    <input
      className={cn(
        FIELD,
        HEIGHT[size],
        PADDING[size],
        leading !== undefined && "pl-9",
        trailing !== undefined && "pr-8",
        className,
      )}
      {...props}
    />
  );
  if (leading === undefined && trailing === undefined) {
    return input;
  }
  return (
    <div data-input-field className={cn("relative flex w-full items-center", fieldClassName)}>
      {leading !== undefined && (
        <span className="pointer-events-none absolute left-3 flex items-center text-ink-faint">
          {leading}
        </span>
      )}
      {input}
      {trailing !== undefined && (
        <span className="absolute right-1 flex items-center">{trailing}</span>
      )}
    </div>
  );
}

/** Props of {@link Textarea}. */
export interface TextareaProps extends Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "size"> {
  /** The minimum height: the control height of this size. */
  size?: ControlSize;
  ref?: Ref<HTMLTextAreaElement>;
}

/**
 * A multi-line text field. No resize grip: the native one ignores the theme; give it `rows` for room to write.
 */
export function Textarea({ size = "xl", className, ...props }: TextareaProps) {
  return (
    <textarea
      className={cn(FIELD, MIN_HEIGHT[size], PADDING[size], "resize-none py-3", className)}
      {...props}
    />
  );
}
