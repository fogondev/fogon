import { findTags, type Rule, stripComments, under, type Violation } from "../scan.ts";

/** Rule 3: headings are `PageTitle` / `SectionHeading`; only `packages/ui` may style a raw `<h1>`–`<h6>`. */
export const noHandStyledHeadings: Rule = {
  name: "no-hand-styled-headings",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (under(file, "packages/ui/")) {
        continue;
      }
      for (const tag of findTags(stripComments(file.text))) {
        if (/^h[1-6]$/.test(tag.name) && /\b(className|class)\s*=/.test(tag.attrs)) {
          violations.push({
            rule: "no-hand-styled-headings",
            path: file.path,
            line: tag.line,
            message: `<${tag.name}> has a className: use PageTitle for the page's title or SectionHeading for a section.`,
          });
        }
      }
    }
    return violations;
  },
};
