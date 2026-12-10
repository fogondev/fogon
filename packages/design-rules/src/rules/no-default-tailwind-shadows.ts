import { type Rule, stripComments, type Violation } from "../scan.ts";

/** Tailwind's own shadow steps and arbitrary shadows (`shadow-md`, `hover:shadow-lg`, `shadow-[…]`). */
const DEFAULT_SHADOW = /(?<![\w-])shadow-(?:(?:2xs|xs|sm|md|lg|xl|2xl|inner)(?![\w-])|\[)/;

/**
 * Rule 16: elevation comes from the three tokens. The token CSS resets Tailwind's default shadows, so a default
 * step would draw nothing and an arbitrary one would skip both themes.
 */
export const noDefaultTailwindShadows: Rule = {
  name: "no-default-tailwind-shadows",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (file.path.startsWith("packages/ui-tokens/")) {
        continue;
      }
      stripComments(file.text)
        .split("\n")
        .forEach((text, index) => {
          if (DEFAULT_SHADOW.test(text)) {
            violations.push({
              rule: "no-default-tailwind-shadows",
              path: file.path,
              line: index + 1,
              message:
                "A Tailwind default or arbitrary shadow found: use the elevation tokens, shadow-raised (a picked segment, a tooltip), shadow-overlay (popovers, menus, toasts) or shadow-dialog (dialogs, sheets); cards stay flat.",
            });
          }
        });
    }
    return violations;
  },
};
