import { lineAt, type Rule, stripComments, type Violation } from "../scan.ts";

// A focus utility that paints in the primary color: `focus-visible:outline-primary`,
// `has-[textarea:focus-visible]:ring-primary/15`, `focus-within:border-primary`.
const FOCUS_CLASS = /focus(?:-visible|-within)?[^\s"'`]*?(?:outline|ring|border)-primary\b/g;
// A `:focus-visible` (or `:focus`) block in a stylesheet whose outline is the primary color.
const FOCUS_CSS = /:focus(?:-visible)?[^{]*\{[^}]*outline[^;}]*--fogon-color-primary/g;

/** Rule 17: the focus ring is the focus token (Core in the dark theme), never the primary action's Flame. */
export const focusRingToken: Rule = {
  name: "focus-ring-token",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      const text = stripComments(file.text);
      for (const pattern of [FOCUS_CLASS, FOCUS_CSS]) {
        for (const match of text.matchAll(pattern)) {
          const offset = (match.index ?? 0) + match[0].lastIndexOf("primary");
          violations.push({
            rule: "focus-ring-token",
            path: file.path,
            line: lineAt(text, offset),
            message:
              "A focus style in the primary color: the focus ring is `--fogon-color-focus` (`outline-focus`, `ring-focus`), 2 px, offset 2, so it never reads as a primary action.",
          });
        }
      }
    }
    return violations;
  },
};
