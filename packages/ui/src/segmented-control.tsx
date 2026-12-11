import { ToggleGroup } from "radix-ui";
import type { ReactNode } from "react";
import { cn } from "./lib/cn.ts";

/** One option of a {@link SegmentedControl}. */
export interface SegmentedOption<Value extends string> {
  value: Value;
  label: ReactNode;
  /** A count shown after the label (how many runs are in this state). */
  count?: number;
  /** A 16 px Lucide icon before the label (decorative). */
  icon?: ReactNode;
  disabled?: boolean;
}

/** Props of {@link SegmentedControl}. */
export interface SegmentedControlProps<Value extends string> {
  /** The group's accessible name ("Status", "Period"). */
  label: string;
  value: Value;
  onValueChange: (value: Value) => void;
  options: readonly SegmentedOption<Value>[];
  /** `sm` (32 px) inside toolbars and section headers, `default` (36 px) on its own. */
  size?: "sm" | "default";
  className?: string;
}

const SIZE = {
  sm: { root: "h-[var(--fogon-control-height-sm)]", item: "px-3 text-body" },
  default: { root: "h-[var(--fogon-control-height-default)]", item: "px-3.5 text-body" },
} as const;

/**
 * Two to four exclusive options side by side: a status filter, a period. A radio group: arrow keys move between
 * the options and Space or Enter picks one; one option is always picked.
 */
export function SegmentedControl<Value extends string>({
  label,
  value,
  onValueChange,
  options,
  size = "default",
  className,
}: SegmentedControlProps<Value>) {
  return (
    <ToggleGroup.Root
      type="single"
      aria-label={label}
      value={value}
      // Radix sends "" when the picked option is pressed again; a segmented control always keeps one.
      onValueChange={(next) => {
        if (next !== "") {
          onValueChange(next as Value);
        }
      }}
      className={cn(
        "inline-flex max-w-full items-stretch gap-0.5 rounded-control border border-line-control bg-surface-background p-0.5",
        SIZE[size].root,
        className,
      )}
    >
      {options.map((option) => (
        <ToggleGroup.Item
          key={option.value}
          value={option.value}
          disabled={option.disabled}
          className={cn(
            "inline-flex min-w-0 items-center justify-center gap-1.5 rounded-[calc(var(--fogon-radius-control)-3px)] font-medium whitespace-nowrap text-ink-muted transition-colors hover:text-ink-foreground focus-visible:outline-offset-0 disabled:pointer-events-none disabled:text-ink-quiet data-[state=on]:bg-surface-raised data-[state=on]:font-semibold data-[state=on]:text-ink-foreground data-[state=on]:shadow-raised data-[state=on]:ring-1 data-[state=on]:ring-line-control",
            SIZE[size].item,
          )}
        >
          {option.icon}
          <span className="truncate">{option.label}</span>
          {option.count !== undefined && (
            <span className="text-label font-normal text-ink-faint tabular-nums">
              {option.count}
            </span>
          )}
        </ToggleGroup.Item>
      ))}
    </ToggleGroup.Root>
  );
}
