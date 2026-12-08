import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noHandStyledHeadings } from "./no-hand-styled-headings.ts";

describe("no-hand-styled-headings", () => {
  it("holds over the repository's source", () => {
    expect(noHandStyledHeadings.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    const violations = noHandStyledHeadings.check([
      { path: "apps/desktop/src/a.tsx", text: '<h2 className="text-title">Hi</h2>' },
    ]);
    expect(violations.length).toBeGreaterThan(0);
    for (const violation of violations) {
      expect(violation.message).toContain("PageTitle");
      expect(violation.line).toBeGreaterThan(0);
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      noHandStyledHeadings.check([
        { path: "apps/desktop/src/a.tsx", text: "<h2>Hi</h2>" },
        { path: "packages/ui/src/a.tsx", text: '<h1 className="text-display">Hi</h1>' },
      ]),
    ).toEqual([]);
  });
});
