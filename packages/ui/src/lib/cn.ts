import { type ClassValue, clsx } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

const TYPE_SCALE = [
  "caption",
  "label",
  "body-sm",
  "body",
  "body-lg",
  "title",
  "heading",
  "display",
];

// The token utilities are custom names: tell tailwind-merge which group each belongs to, or `text-caption`
// and `text-ink-muted` would be taken for the same kind of class and one would be dropped.
const merge = extendTailwindMerge({
  extend: {
    classGroups: {
      "font-size": [{ text: TYPE_SCALE }],
      rounded: [{ rounded: ["control", "card", "dialog", "chip"] }],
    },
  },
});

/** Joins class names and resolves conflicts, the last one winning. */
export function cn(...inputs: ClassValue[]): string {
  return merge(clsx(inputs));
}
