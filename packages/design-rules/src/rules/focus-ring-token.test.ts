import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { focusRingToken } from "./focus-ring-token.ts";

describe("focus-ring-token", () => {
  it("holds over the repository's source", () => {
    expect(focusRingToken.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    const violations = focusRingToken.check([
      {
        path: "apps/desktop/src/a.tsx",
        text: 'const a = <div className="focus-visible:outline-primary" />;\nconst b = 1;',
      },
      {
        path: "packages/ui/src/b.tsx",
        text: 'const b = "has-[textarea:focus-visible]:ring-primary/15";',
      },
      {
        path: "apps/desktop/src/c.css",
        text: ":focus-visible {\n  outline: 2px solid var(--fogon-color-primary);\n}",
      },
    ]);
    expect(violations.map((violation) => violation.line)).toEqual([1, 1, 2]);
    for (const violation of violations) {
      expect(violation.message).toContain("focus");
      expect(violation.message).toContain("--fogon-color-focus");
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      focusRingToken.check([
        {
          path: "apps/desktop/src/a.tsx",
          text: 'const a = <div className="focus-visible:outline-focus bg-primary hover:border-primary" />;',
        },
        {
          path: "apps/desktop/src/b.css",
          text: ":focus-visible {\n  outline: 2px solid var(--fogon-color-focus);\n}\n.a { color: var(--fogon-color-primary); }",
        },
      ]),
    ).toEqual([]);
  });
});
