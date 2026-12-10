import { Search, X } from "lucide-react";
import { type KeyboardEvent, type Ref, useRef } from "react";
import { IconButton } from "./button.tsx";
import { Input, type InputProps } from "./input.tsx";
import { cn } from "./lib/cn.ts";

/** Props of {@link SearchInput}. */
export interface SearchInputProps
  extends Omit<InputProps, "type" | "value" | "onChange" | "leading" | "trailing" | "aria-label"> {
  /** The accessible name ("Issue", "Search runs"). */
  label: string;
  value: string;
  onValueChange: (value: string) => void;
  /** The clear button's name. */
  clearLabel?: string;
  ref?: Ref<HTMLInputElement>;
}

/**
 * A search field: the search icon, the placeholder, and a clear button once there is text. `Esc` clears too; the
 * focus stays in the field either way.
 */
export function SearchInput({
  label,
  value,
  onValueChange,
  clearLabel = "Clear search",
  size = "default",
  onKeyDown,
  className,
  ref,
  ...props
}: SearchInputProps) {
  const inner = useRef<HTMLInputElement | null>(null);
  const clear = () => {
    onValueChange("");
    inner.current?.focus();
  };
  return (
    <Input
      {...props}
      ref={(node) => {
        inner.current = node;
        if (typeof ref === "function") {
          ref(node);
        } else if (ref) {
          ref.current = node;
        }
      }}
      type="search"
      aria-label={label}
      size={size}
      value={value}
      onChange={(event) => onValueChange(event.target.value)}
      onKeyDown={(event: KeyboardEvent<HTMLInputElement>) => {
        onKeyDown?.(event);
        if (event.key === "Escape" && value !== "" && !event.defaultPrevented) {
          event.preventDefault();
          clear();
        }
      }}
      // The browser's own clear button would double ours.
      className={cn("[&::-webkit-search-cancel-button]:appearance-none", className)}
      leading={<Search aria-hidden size={16} strokeWidth={1.75} />}
      trailing={
        value === "" ? undefined : (
          <IconButton label={clearLabel} size="xs" onClick={clear}>
            <X aria-hidden size={14} strokeWidth={1.75} />
          </IconButton>
        )
      }
    />
  );
}
