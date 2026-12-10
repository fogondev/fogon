import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noBareZIndex } from "./no-bare-z-index.ts";

describe("no-bare-z-index", () => {
  it("holds over the repository's source", () => {
    expect(noBareZIndex.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const text of [
      '<div className="fixed inset-0 z-50" />',
      '<div className="relative -z-10" />',
      '<div className="sticky top-0 z-[60]" />',
      '<div className="md:z-20" />',
      "<div style={{ zIndex: 100 }} />",
      ".overlay { z-index: 10; }",
    ]) {
      const violations = noBareZIndex.check([{ path: "apps/desktop/src/app/Sidebar.tsx", text }]);
      expect(violations.length, text).toBe(1);
      expect(violations[0]?.message).toContain("--fogon-z-");
      expect(violations[0]?.line).toBe(1);
    }
  });

  it("accepts the layer tokens and names that only look like a z-index", () => {
    expect(
      noBareZIndex.check([
        {
          path: "packages/ui/src/sheet.tsx",
          text: '// never a bare z-50\n<div className="z-(--fogon-z-sheet) size-10 fogon-z-x" />',
        },
        { path: "packages/ui-tokens/src/css.ts", text: '"  --fogon-z-sticky: 10;"' },
      ]),
    ).toEqual([]);
  });
});
