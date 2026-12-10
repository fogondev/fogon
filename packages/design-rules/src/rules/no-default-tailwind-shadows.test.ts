import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noDefaultTailwindShadows } from "./no-default-tailwind-shadows.ts";

describe("no-default-tailwind-shadows", () => {
  it("holds over the repository's source", () => {
    expect(noDefaultTailwindShadows.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const text of [
      '<div className="rounded-card shadow-md" />',
      '<div className="hover:shadow-lg" />',
      '<div className="shadow-sm border" />',
      '<div className="shadow-[0_1px_2px_black]" />',
    ]) {
      const violations = noDefaultTailwindShadows.check([
        { path: "apps/desktop/src/screens/chat/Composer.tsx", text },
      ]);
      expect(violations.length, text).toBe(1);
      expect(violations[0]?.message).toContain("shadow-raised");
      expect(violations[0]?.line).toBe(1);
    }
  });

  it("accepts the elevation tokens", () => {
    expect(
      noDefaultTailwindShadows.check([
        {
          path: "apps/desktop/src/a.tsx",
          text: '// not shadow-md\n<div className="shadow-raised hover:shadow-overlay shadow-dialog shadow-none" />',
        },
        { path: "packages/ui-tokens/src/css.ts", text: '"  --shadow-sm: initial;"' },
      ]),
    ).toEqual([]);
  });
});
