import { lineAt, type Rule, stripComments, type Violation } from "../scan.ts";

/** An import from `react-router` whose names include `NavLink`, on one line or several. */
const NAVLINK_IMPORT =
  /\bimport\s*(?:type\s+)?\{[^}]*\bNavLink\b[^}]*\}\s*from\s*["']react-router/g;

/**
 * Rule 12: `NavLink` (a link that knows it is active) is the sidebar's; screens link through the shared components.
 * Screens may still import `Link`, to put it inside `Button asChild`.
 */
export const noNavlinkInScreens: Rule = {
  name: "no-navlink-in-screens",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (!file.path.startsWith("apps/desktop/src/screens/")) {
        continue;
      }
      const text = stripComments(file.text);
      for (const match of text.matchAll(NAVLINK_IMPORT)) {
        violations.push({
          rule: "no-navlink-in-screens",
          path: file.path,
          line: lineAt(text, match.index),
          message:
            "NavLink imported in a screen: it is the sidebar's (apps/desktop/src/app/Sidebar.tsx). Link with the shared component's renderLink={routerLink}, or put Link in Button asChild.",
        });
      }
    }
    return violations;
  },
};
