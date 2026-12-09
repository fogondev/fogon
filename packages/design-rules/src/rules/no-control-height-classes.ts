import { findTags, type Rule, stripComments, type Violation } from "../scan.ts";

const CONTROLS = new Set(["Button", "IconButton", "Input", "Textarea", "Select", "SelectTrigger"]);

// h-8, min-h-9, size-6, with any variant prefix (`md:h-8`) and arbitrary values (`h-[30px]`).
const HEIGHT_CLASS = /(?<![\w-])(?:[\w-]+:)*(?:min-h|h|size)-(?:\[[^\]]*\]|[\w./]+)/;

/** Rule 2: control heights come from the `size` prop (24/28/32/36/48), never from a utility class. */
export const noControlHeightClasses: Rule = {
  name: "no-control-height-classes",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      for (const tag of findTags(stripComments(file.text))) {
        if (!CONTROLS.has(tag.name)) {
          continue;
        }
        const found = HEIGHT_CLASS.exec(tag.attrs);
        if (found !== null) {
          violations.push({
            rule: "no-control-height-classes",
            path: file.path,
            line: tag.line,
            message: `<${tag.name}> sets its height with "${found[0]}": pick the size prop (size="sm", "md", ...) instead.`,
          });
        }
      }
    }
    return violations;
  },
};
