import type { InputHTMLAttributes, Ref, TextareaHTMLAttributes } from "react";
import { cn } from "./lib/cn.ts";
import { type ControlSize, HEIGHT, MIN_HEIGHT, PADDING } from "./lib/size.ts";

const FIELD =
  "w-full rounded-control border border-surface-border bg-surface-card text-ink-foreground placeholder:text-ink-faint transition-colors duration-150 hover:border-ink-quiet aria-[invalid=true]:border-status-failed disabled:cursor-not-allowed disabled:opacity-50";

/** Props of {@link Input}. */
export interface InputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, "size"> {
  size?: ControlSize;
  ref?: Ref<HTMLInputElement>;
}

/** A single-line text field. Pair it with a label and, on error, `aria-invalid` and a `FieldError`. */
export function Input({ size = "default", className, ...props }: InputProps) {
  return <input className={cn(FIELD, HEIGHT[size], PADDING[size], className)} {...props} />;
}

/** Props of {@link Textarea}. */
export interface TextareaProps extends Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "size"> {
  /** The minimum height: the control height of this size. */
  size?: ControlSize;
  ref?: Ref<HTMLTextAreaElement>;
}

/** A multi-line text field. */
export function Textarea({ size = "xl", className, ...props }: TextareaProps) {
  return (
    <textarea
      className={cn(FIELD, MIN_HEIGHT[size], PADDING[size], "py-2", className)}
      {...props}
    />
  );
}
