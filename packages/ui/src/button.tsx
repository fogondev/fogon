import { Slot } from "radix-ui";
import { type ButtonHTMLAttributes, createContext, type Ref, useContext } from "react";
import { cn } from "./lib/cn.ts";
import { type ControlSize, HEIGHT, PADDING, WIDTH } from "./lib/size.ts";

/** The button variants. `destructive` looks neutral until it sits inside a confirm dialog. */
export type ButtonVariant = "primary" | "secondary" | "ghost" | "destructive";

/** Every variant, in the order the gallery shows them. */
export const BUTTON_VARIANTS: readonly ButtonVariant[] = [
  "primary",
  "secondary",
  "ghost",
  "destructive",
];

/** True inside a confirm dialog: the only place where the destructive style is allowed. */
export const ConfirmScope = createContext(false);

const BASE =
  "inline-flex shrink-0 items-center justify-center gap-2 rounded-control font-medium whitespace-nowrap transition-colors duration-150 disabled:pointer-events-none disabled:opacity-50";

const STYLES: Record<ButtonVariant, string> = {
  primary: "bg-primary text-primary-foreground hover:opacity-90",
  secondary:
    "border border-surface-border bg-surface-raised text-ink-foreground hover:bg-surface-border",
  ghost: "text-ink-muted hover:bg-surface-raised hover:text-ink-foreground",
  destructive: "bg-status-destructive text-primary-foreground hover:opacity-90",
};

/** The class list of a button, with the destructive variant resolved against the confirm scope. */
export function buttonClass(variant: ButtonVariant, confirming: boolean): string {
  return STYLES[variant === "destructive" && !confirming ? "secondary" : variant];
}

/** Props of {@link Button}. */
export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ControlSize;
  /** Render the child element instead of a `<button>` (a link styled as a button). */
  asChild?: boolean;
  ref?: Ref<HTMLButtonElement>;
}

/** The shared button. One `variant="primary"` per view. */
export function Button({
  variant = "secondary",
  size = "default",
  asChild = false,
  type = "button",
  className,
  ...props
}: ButtonProps) {
  const confirming = useContext(ConfirmScope);
  const Component = asChild ? Slot.Root : "button";
  return (
    <Component
      type={asChild ? undefined : type}
      className={cn(BASE, HEIGHT[size], PADDING[size], buttonClass(variant, confirming), className)}
      {...props}
    />
  );
}

/** Props of {@link IconButton}: a `label` is required, it is the accessible name. */
export interface IconButtonProps
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "aria-label" | "children"> {
  /** The accessible name, also shown as the native tooltip. */
  label: string;
  variant?: ButtonVariant;
  size?: ControlSize;
  /** The icon: a Lucide component at 16 px. */
  children: React.ReactNode;
  ref?: Ref<HTMLButtonElement>;
}

/** A square button that holds only an icon. Without a label it throws: an unnamed icon button is a bug. */
export function IconButton({
  label,
  variant = "ghost",
  size = "default",
  type = "button",
  className,
  ...props
}: IconButtonProps) {
  const confirming = useContext(ConfirmScope);
  if (typeof label !== "string" || label.trim() === "") {
    throw new Error("IconButton needs a non-empty `label`: it is the button's accessible name.");
  }
  return (
    <button
      type={type}
      aria-label={label}
      title={label}
      className={cn(BASE, HEIGHT[size], WIDTH[size], buttonClass(variant, confirming), className)}
      {...props}
    />
  );
}
