import { findTags, type Rule, stripComments, type Violation } from "../scan.ts";

/**
 * Files that may draw an `<a>`, each with its reason. Adding an entry needs a reason a reviewer can read.
 */
export const ALLOWED_RAW_ANCHORS: Readonly<Record<string, string>> = {
  "apps/desktop/src/screens/chat/SafeText.tsx":
    "a link inside untrusted agent prose (D58): https only, the host shown, opened with openOutside; OutsideLink's icon and weight do not fit running text",
};

/** Rule 11: the app never draws an `<a>`; its links go through the router adapter or `OutsideLink`. */
export const noRawAnchors: Rule = {
  name: "no-raw-anchors",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (!file.path.startsWith("apps/desktop/src/") || file.path in ALLOWED_RAW_ANCHORS) {
        continue;
      }
      for (const tag of findTags(stripComments(file.text))) {
        if (tag.name === "a") {
          violations.push({
            rule: "no-raw-anchors",
            path: file.path,
            line: tag.line,
            message:
              "A raw <a> found: inside the app pass renderLink={routerLink} to the shared component (or put Link in Button asChild); out of the app use OutsideLink with onOpen={openOutside}. Both come from apps/desktop/src/app/links.tsx (or add an allow-list entry with a reason).",
          });
        }
      }
    }
    return violations;
  },
};
