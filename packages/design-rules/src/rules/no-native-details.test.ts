import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noNativeDetails } from "./no-native-details.ts";

describe("no-native-details", () => {
  it("holds over the repository's source", () => {
    expect(noNativeDetails.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const path of ["apps/desktop/src/screens/service/Station.tsx", "packages/ui/src/a.tsx"]) {
      const violations = noNativeDetails.check([
        {
          path,
          text: "const a = (\n  <details open>\n    <summary>Advanced</summary>\n  </details>\n);",
        },
      ]);
      expect(violations.length, path).toBe(1);
      expect(violations[0]?.message).toContain("Disclosure");
      expect(violations[0]?.line).toBe(2);
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      noNativeDetails.check([
        {
          path: "apps/desktop/src/a.tsx",
          text: '// never a native <details>\nconst a = <Disclosure title="Advanced">x</Disclosure>;',
        },
      ]),
    ).toEqual([]);
  });
});
