/** The control sizes: 24, 32, 36, 40 and 48 px. Heights are set only through this prop, never by a class. */
export type ControlSize = "xs" | "sm" | "default" | "lg" | "xl";

/** Every size, smallest first (the gallery shows each). */
export const CONTROL_SIZES: readonly ControlSize[] = ["xs", "sm", "default", "lg", "xl"];

/** The height class of a size, read from the generated token variables. */
export const HEIGHT: Record<ControlSize, string> = {
  xs: "h-[var(--fogon-control-height-xs)]",
  sm: "h-[var(--fogon-control-height-sm)]",
  default: "h-[var(--fogon-control-height-default)]",
  lg: "h-[var(--fogon-control-height-lg)]",
  xl: "h-[var(--fogon-control-height-xl)]",
};

/** The width class of a square control of a size. */
export const WIDTH: Record<ControlSize, string> = {
  xs: "w-[var(--fogon-control-height-xs)]",
  sm: "w-[var(--fogon-control-height-sm)]",
  default: "w-[var(--fogon-control-height-default)]",
  lg: "w-[var(--fogon-control-height-lg)]",
  xl: "w-[var(--fogon-control-height-xl)]",
};

/** The minimum height class of a multi-line control of a size. */
export const MIN_HEIGHT: Record<ControlSize, string> = {
  xs: "min-h-[var(--fogon-control-height-xs)]",
  sm: "min-h-[var(--fogon-control-height-sm)]",
  default: "min-h-[var(--fogon-control-height-default)]",
  lg: "min-h-[var(--fogon-control-height-lg)]",
  xl: "min-h-[var(--fogon-control-height-xl)]",
};

/**
 * Horizontal padding and type size that go with a height: body text (14 px) from 32 px up, one step down only in
 * the 24 px row controls, the reading size in the 48 px hero controls (design/ui-design.md, "Type").
 */
export const PADDING: Record<ControlSize, string> = {
  xs: "px-2 text-body-sm",
  sm: "px-3 text-body",
  default: "px-4 text-body",
  lg: "px-5 text-body",
  xl: "px-6 text-body-lg",
};
