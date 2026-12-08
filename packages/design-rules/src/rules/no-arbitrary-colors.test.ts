import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noArbitraryColors } from "./no-arbitrary-colors.ts";

describe("no-arbitrary-colors", () => {
  it("holds over the repository's source", () => {
    expect(noArbitraryColors.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    const violations = noArbitraryColors.check([
      { path: "apps/desktop/src/a.tsx", text: '<div className="bg-[#fff]" />' },
      { path: "apps/desktop/src/b.tsx", text: 'const c = "#1a2b3c";' },
      { path: "apps/desktop/src/c.css", text: "a { color: rgb(1, 2, 3); }" },
      { path: "apps/desktop/src/d.tsx", text: '<p className="text-[12px]" />' },
    ]);
    expect(violations.length).toBeGreaterThan(0);
    for (const violation of violations) {
      expect(violation.message).toContain("token utility");
      expect(violation.line).toBeGreaterThan(0);
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      noArbitraryColors.check([
        {
          path: "apps/desktop/src/a.tsx",
          text: '<div className="bg-surface text-muted" />\n// issue #131 and #abc in a comment',
        },
        { path: "packages/ui-tokens/src/a.ts", text: 'const c = "#ffffff";' },
        { path: "packages/brand/src/assets/a.ts", text: 'const c = "#ff6a1a";' },
      ]),
    ).toEqual([]);
  });
});
