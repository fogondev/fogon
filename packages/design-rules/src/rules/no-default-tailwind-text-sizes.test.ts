import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noDefaultTailwindTextSizes } from "./no-default-tailwind-text-sizes.ts";

describe("no-default-tailwind-text-sizes", () => {
  it("holds over the repository's source", () => {
    expect(noDefaultTailwindTextSizes.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    const violations = noDefaultTailwindTextSizes.check([
      { path: "apps/desktop/src/a.tsx", text: '<p className="text-sm">x</p>' },
      { path: "apps/desktop/src/b.tsx", text: '<p className="md:text-2xl">x</p>' },
    ]);
    expect(violations.length).toBeGreaterThan(0);
    for (const violation of violations) {
      expect(violation.message).toContain("the scale");
      expect(violation.line).toBeGreaterThan(0);
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      noDefaultTailwindTextSizes.check([
        { path: "apps/desktop/src/a.tsx", text: '<p className="text-caption text-muted">x</p>' },
      ]),
    ).toEqual([]);
  });
});
