import { type Rule, stripComments, type Violation } from "../scan.ts";

/** A numeric or arbitrary z-index: `z-50`, `-z-10`, `z-[60]`, `zIndex: 100`, `z-index: 10`. */
const BARE_Z = /(?<![\w-])-?z-(?:\d+|\[[^\]]*\])(?![\w-])|\bzIndex\s*:\s*-?\d|\bz-index\s*:\s*-?\d/;

/** Rule 15: stacking uses the named layers, so a sheet, a popover and a toast never fight over a number. */
export const noBareZIndex: Rule = {
  name: "no-bare-z-index",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (file.path.startsWith("packages/ui-tokens/")) {
        continue;
      }
      stripComments(file.text)
        .split("\n")
        .forEach((text, index) => {
          if (BARE_Z.test(text)) {
            violations.push({
              rule: "no-bare-z-index",
              path: file.path,
              line: index + 1,
              message:
                "A bare z-index found: stack with a layer token, z-(--fogon-z-sticky), --fogon-z-rail-overlay, -sheet, -dialog, -popover, -toast or -tooltip.",
            });
          }
        });
    }
    return violations;
  },
};
