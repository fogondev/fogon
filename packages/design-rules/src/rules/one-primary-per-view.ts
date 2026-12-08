import { findTags, type Rule, stripComments, type Violation } from "../scan.ts";

/**
 * Screen modules that may hold more than one primary button, each with its reason (a dialog adds its own primary,
 * a gallery shows every variant). Adding an entry needs a reason a reviewer can read.
 */
export const ALLOWED_EXTRA_PRIMARIES: Readonly<Record<string, string>> = {
  "apps/desktop/src/screens/gallery/": "the gallery shows every variant on purpose",
};

const PRIMARY = /\bvariant\s*=\s*(?:"primary"|'primary'|\{\s*["']primary["']\s*\})/;

/** Rule 6: a screen has one primary action at a time; the rest are secondary, ghost or quiet. */
export const onePrimaryPerView: Rule = {
  name: "one-primary-per-view",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (!file.path.startsWith("apps/desktop/src/screens/")) {
        continue;
      }
      if (Object.keys(ALLOWED_EXTRA_PRIMARIES).some((prefix) => file.path.startsWith(prefix))) {
        continue;
      }
      const primaries = findTags(stripComments(file.text)).filter(
        (tag) => tag.name === "Button" && PRIMARY.test(tag.attrs),
      );
      const second = primaries[1];
      if (second !== undefined) {
        violations.push({
          rule: "one-primary-per-view",
          path: file.path,
          line: second.line,
          message: `${primaries.length} primary buttons in one screen module: keep one variant="primary" and make the others secondary (or add an allow-list entry with a reason).`,
        });
      }
    }
    return violations;
  },
};
