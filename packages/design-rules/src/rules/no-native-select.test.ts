import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noNativeSelect } from "./no-native-select.ts";

describe("no-native-select", () => {
  it("holds over the repository's source", () => {
    expect(noNativeSelect.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    const violations = noNativeSelect.check([
      {
        path: "apps/desktop/src/a.tsx",
        text: "const a = <select value={x}><option>1</option></select>;",
      },
    ]);
    expect(violations.length).toBeGreaterThan(0);
    for (const violation of violations) {
      expect(violation.message).toContain("shared Select");
      expect(violation.line).toBeGreaterThan(0);
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      noNativeSelect.check([
        {
          path: "apps/desktop/src/a.tsx",
          text: "// a <select> in a comment\nconst a = <Select value={x} />;",
        },
      ]),
    ).toEqual([]);
  });
});
