import { lineAt, type Rule, stripComments, type Violation } from "../scan.ts";

const DEFAULT_SIZE = /(?<![\w-])(?:[\w-]+:)*text-(?:xs|sm|base|lg|xl|[2-9]xl)(?![\w-])/g;

/** Rule 5: only the type scale's names exist (`text-caption` ... `text-display`); Tailwind's defaults are removed. */
export const noDefaultTailwindTextSizes: Rule = {
  name: "no-default-tailwind-text-sizes",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      const text = stripComments(file.text);
      for (const match of text.matchAll(DEFAULT_SIZE)) {
        violations.push({
          rule: "no-default-tailwind-text-sizes",
          path: file.path,
          line: lineAt(text, match.index),
          message: `"${match[0]}" is a Tailwind default size: use the scale's name (text-caption, text-label, text-body, text-title, text-display, ...).`,
        });
      }
    }
    return violations;
  },
};
