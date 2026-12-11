import { findTags, type Rule, stripComments, type Violation } from "../scan.ts";

/** Rule 13: tables are `DataTable` outside `packages/ui`; it carries alignment, sorting and narrow columns. */
export const noNativeTables: Rule = {
  name: "no-native-tables",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (file.path.startsWith("packages/ui/")) {
        continue;
      }
      for (const tag of findTags(stripComments(file.text))) {
        if (tag.name === "table") {
          violations.push({
            rule: "no-native-tables",
            path: file.path,
            line: tag.line,
            message:
              "Native <table> found: use DataTable from @fogon/ui (aligned columns, sorting, a sticky header, columns that hide in a narrow container); records read one by one are a List.",
          });
        }
      }
    }
    return violations;
  },
};
