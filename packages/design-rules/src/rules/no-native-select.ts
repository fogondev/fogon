import { findTags, type Rule, stripComments, type Violation } from "../scan.ts";

/** Rule 1: no native `<select>`; the shared select or segmented control looks and behaves the same everywhere. */
export const noNativeSelect: Rule = {
  name: "no-native-select",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      for (const tag of findTags(stripComments(file.text))) {
        if (tag.name === "select") {
          violations.push({
            rule: "no-native-select",
            path: file.path,
            line: tag.line,
            message:
              "Native <select> found: use the shared Select (or a segmented control for two to four options).",
          });
        }
      }
    }
    return violations;
  },
};
