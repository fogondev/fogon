import { findTags, type Rule, stripComments, type Violation } from "../scan.ts";

/** A `type` attribute that asks the browser for its own date or time picker, quoted or in braces. */
const DATE_TYPE = /\btype\s*=\s*(?:\{\s*)?["'](?:date|datetime-local|time|month|week)["']/;

/** Rule 9: no native date or time input; its picker ignores the theme and differs on every OS. */
export const noNativeDateInputs: Rule = {
  name: "no-native-date-inputs",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      for (const tag of findTags(stripComments(file.text))) {
        if ((tag.name === "input" || tag.name === "Input") && DATE_TYPE.test(tag.attrs)) {
          violations.push({
            rule: "no-native-date-inputs",
            path: file.path,
            line: tag.line,
            message:
              "A native date or time input found: use DateRangePicker from @fogon/ui (themed, keyboard-driven); a picker it does not offer yet goes into @fogon/ui.",
          });
        }
      }
    }
    return violations;
  },
};
