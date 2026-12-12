import { type InputHTMLAttributes, type ReactNode, type Ref, useId } from "react";
import { cn } from "./lib/cn.ts";

/** Props of {@link Checkbox}. */
export interface CheckboxProps
  extends Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "onChange" | "size"> {
  /** What ticking it means: its accessible name, always visible. */
  label: ReactNode;
  /** A quiet line under the label (a runtime's state, a consequence). */
  description?: ReactNode;
  /** Called with the new state. */
  onCheckedChange?: (checked: boolean) => void;
  ref?: Ref<HTMLInputElement>;
}

/**
 * One option the human ticks (a runtime to encrypt a secret to). The box is the native one in the app's accent, so
 * keyboard, focus and the screen reader work as everywhere; the label is clickable and names it.
 */
export function Checkbox({
  label,
  description,
  onCheckedChange,
  className,
  id,
  ...props
}: CheckboxProps) {
  const auto = useId();
  const inputId = id ?? auto;
  const hint = `${inputId}-description`;
  return (
    <div className={cn("flex items-start gap-2.5", className)}>
      <input
        {...props}
        id={inputId}
        type="checkbox"
        aria-describedby={description === undefined ? undefined : hint}
        onChange={(event) => onCheckedChange?.(event.target.checked)}
        className="mt-0.5 size-4 shrink-0 cursor-pointer accent-primary disabled:cursor-not-allowed"
      />
      <label
        htmlFor={inputId}
        className="flex min-w-0 cursor-pointer flex-col text-body text-ink-foreground"
      >
        {label}
        {description === undefined ? null : (
          <span id={hint} className="text-body-sm text-ink-muted">
            {description}
          </span>
        )}
      </label>
    </div>
  );
}
