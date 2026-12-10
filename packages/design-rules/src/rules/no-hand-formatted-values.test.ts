import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noHandFormattedValues } from "./no-hand-formatted-values.ts";

describe("no-hand-formatted-values", () => {
  it("holds over the repository's source", () => {
    expect(noHandFormattedValues.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const text of [
      'const day = new Intl.DateTimeFormat("en-US", { month: "short" }).format(at);',
      "const cost = new Intl.NumberFormat().format(n);",
      'const ago = new Intl.RelativeTimeFormat("en").format(-5, "minute");',
      "const shown = new Date(run.started_at).toLocaleString();",
      "const day = date.toLocaleDateString();",
      "const time = date.toLocaleTimeString([], { hour: '2-digit' });",
      "const total = count.toLocaleString();",
    ]) {
      for (const path of [
        "apps/desktop/src/screens/activity/Stats.tsx",
        "packages/ui/src/records.tsx",
      ]) {
        const violations = noHandFormattedValues.check([{ path, text }]);
        expect(violations.length, `${path}: ${text}`).toBe(1);
        expect(violations[0]?.message).toContain("Timestamp");
        expect(violations[0]?.message).toContain("labels.ts");
        expect(violations[0]?.line).toBe(1);
      }
    }
  });

  it("accepts the formatters' own module, types and comments", () => {
    expect(
      noHandFormattedValues.check([
        {
          path: "packages/ui/src/labels.ts",
          text: 'const COUNT = new Intl.NumberFormat("en-US");',
        },
        {
          path: "packages/ui/src/lib/dates.ts",
          text: 'new Intl.DateTimeFormat("en-US").format(d);',
        },
        {
          path: "apps/desktop/src/a.ts",
          text: "// never toLocaleString() here\nlet o: Intl.DateTimeFormatOptions;\nconst s = d.toISOString();",
        },
      ]),
    ).toEqual([]);
  });
});
