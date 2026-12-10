import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noNavlinkInScreens } from "./no-navlink-in-screens.ts";

describe("no-navlink-in-screens", () => {
  it("holds over the repository's source", () => {
    expect(noNavlinkInScreens.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const text of [
      'import { NavLink } from "react-router";',
      'import {\n  Link,\n  NavLink,\n  useParams,\n} from "react-router";',
    ]) {
      const violations = noNavlinkInScreens.check([
        { path: "apps/desktop/src/screens/line/Line.tsx", text },
      ]);
      expect(violations.length, text).toBe(1);
      expect(violations[0]?.message).toContain("routerLink");
      expect(violations[0]?.line).toBe(1);
    }
  });

  it("accepts the app's chrome, Link in a screen, and comments", () => {
    expect(
      noNavlinkInScreens.check([
        {
          path: "apps/desktop/src/app/Sidebar.tsx",
          text: 'import { NavLink } from "react-router";',
        },
        {
          path: "apps/desktop/src/screens/chat/Chat.tsx",
          text: '// not a NavLink\nimport { Link, useParams } from "react-router";',
        },
      ]),
    ).toEqual([]);
  });
});
