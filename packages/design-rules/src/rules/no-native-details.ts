import { findTags, type Rule, stripComments, type Violation } from "../scan.ts";

/** Rule 8: no native `<details>`; `Disclosure` opens with the theme's button, chevron, focus ring and motion. */
export const noNativeDetails: Rule = {
  name: "no-native-details",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      for (const tag of findTags(stripComments(file.text))) {
        if (tag.name === "details") {
          violations.push({
            rule: "no-native-details",
            path: file.path,
            line: tag.line,
            message:
              "Native <details> found: use Disclosure from @fogon/ui (one button, a chevron that turns, the theme's focus ring and motion).",
          });
        }
      }
    }
    return violations;
  },
};
