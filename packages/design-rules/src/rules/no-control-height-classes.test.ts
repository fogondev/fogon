import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noControlHeightClasses } from "./no-control-height-classes.ts";

describe("no-control-height-classes", () => {
  it("holds over the repository's source", () => {
    expect(noControlHeightClasses.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    const violations = noControlHeightClasses.check([
      { path: "apps/desktop/src/a.tsx", text: '<Button className="px-2 h-8">Go</Button>' },
      { path: "apps/desktop/src/b.tsx", text: '<Input className="md:min-h-9" />' },
      { path: "apps/desktop/src/c.tsx", text: '<SelectTrigger className={cn("size-6")} />' },
    ]);
    expect(violations.length).toBeGreaterThan(0);
    for (const violation of violations) {
      expect(violation.message).toContain("size prop");
      expect(violation.line).toBeGreaterThan(0);
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      noControlHeightClasses.check([
        {
          path: "apps/desktop/src/a.tsx",
          text: '<Button size="sm" className="px-2">Go</Button>\n<div className="h-8" />',
        },
      ]),
    ).toEqual([]);
  });
});
