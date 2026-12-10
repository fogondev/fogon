import { type Rule, stripComments, type Violation } from "../scan.ts";

/** The modules that hold the formatters: everything else formats through them. */
const FORMATTERS = new Set(["packages/ui/src/labels.ts", "packages/ui/src/lib/dates.ts"]);

/** An `Intl` formatter built or called (`new Intl.DateTimeFormat(`), or a `toLocale…String(` call. */
const HAND_FORMAT = /\bIntl\.[A-Za-z]+\s*\(|\.toLocale(?:Date|Time)?String\s*\(/;

/** Rule 10: dates and numbers are formatted in one place, so every screen says them the same way. */
export const noHandFormattedValues: Rule = {
  name: "no-hand-formatted-values",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (FORMATTERS.has(file.path)) {
        continue;
      }
      stripComments(file.text)
        .split("\n")
        .forEach((text, index) => {
          if (HAND_FORMAT.test(text)) {
            violations.push({
              rule: "no-hand-formatted-values",
              path: file.path,
              line: index + 1,
              message:
                "A date or number formatted by hand: show a moment with Timestamp and format values with the helpers of packages/ui/src/labels.ts (formatRelativeTime, formatDay, formatCost, formatCount…); add a helper there if none fits.",
            });
          }
        });
    }
    return violations;
  },
};
