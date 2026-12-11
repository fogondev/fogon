import { Check, ChevronDown } from "lucide-react";
import { Select as Primitive } from "radix-ui";
import type { ReactNode } from "react";
import { cn } from "./lib/cn.ts";
import { type ControlSize, HEIGHT, PADDING } from "./lib/size.ts";

/** One option of a {@link Select}. Radix reserves the empty string: use a value such as `all` for "no filter". */
export interface SelectOption {
  value: string;
  label: ReactNode;
  disabled?: boolean;
}

/** Props of {@link Select}. */
export interface SelectProps {
  /** The accessible name, when no visible `<label>` points at `id`. */
  label?: string;
  id?: string;
  /** The picked value; `undefined` shows the placeholder. */
  value?: string;
  onValueChange: (value: string) => void;
  options: readonly SelectOption[];
  placeholder?: string;
  size?: ControlSize;
  disabled?: boolean;
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  className?: string;
}

/**
 * The shared select (never a native `<select>`): a trigger that looks like a field and a themed list. For two to
 * four options that fit side by side, use a `SegmentedControl` instead.
 */
export function Select({
  label,
  id,
  value,
  onValueChange,
  options,
  placeholder,
  size = "default",
  disabled,
  open,
  defaultOpen,
  onOpenChange,
  className,
}: SelectProps) {
  return (
    <Primitive.Root
      value={value}
      onValueChange={onValueChange}
      disabled={disabled}
      open={open}
      defaultOpen={defaultOpen}
      onOpenChange={onOpenChange}
    >
      <Primitive.Trigger
        id={id}
        aria-label={label}
        className={cn(
          "inline-flex min-w-0 items-center justify-between gap-2 rounded-control border border-surface-border bg-surface-card text-left text-ink-foreground transition-colors hover:border-ink-quiet focus-visible:outline-offset-0 disabled:cursor-not-allowed disabled:bg-surface-raised disabled:text-ink-faint data-[placeholder]:text-ink-faint",
          HEIGHT[size],
          PADDING[size],
          "pr-2",
          className,
        )}
      >
        <span className="truncate">
          <Primitive.Value placeholder={placeholder} />
        </span>
        <Primitive.Icon className="flex shrink-0 text-ink-faint">
          <ChevronDown aria-hidden size={16} strokeWidth={1.75} />
        </Primitive.Icon>
      </Primitive.Trigger>
      <Primitive.Portal>
        <Primitive.Content
          position="popper"
          sideOffset={4}
          className="fogon-pop z-(--fogon-z-popover) max-h-(--radix-select-content-available-height) min-w-(--radix-select-trigger-width) overflow-hidden rounded-control border border-surface-border bg-surface-raised text-ink-foreground shadow-overlay"
        >
          <Primitive.Viewport className="p-1">
            {options.map((option) => (
              <Primitive.Item
                key={option.value}
                value={option.value}
                disabled={option.disabled}
                className="relative flex h-[var(--fogon-control-height-default)] cursor-default items-center gap-2 rounded-[calc(var(--fogon-radius-control)-4px)] pr-8 pl-2.5 text-body-sm text-ink-foreground outline-none select-none data-[disabled]:text-ink-quiet data-[highlighted]:bg-surface-border"
              >
                <Primitive.ItemText>{option.label}</Primitive.ItemText>
                <Primitive.ItemIndicator className="absolute right-2.5 flex items-center text-primary">
                  <Check aria-hidden size={16} strokeWidth={1.75} />
                </Primitive.ItemIndicator>
              </Primitive.Item>
            ))}
          </Primitive.Viewport>
        </Primitive.Content>
      </Primitive.Portal>
    </Primitive.Root>
  );
}
