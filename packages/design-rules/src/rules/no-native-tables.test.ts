import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noNativeTables } from "./no-native-tables.ts";

describe("no-native-tables", () => {
  it("holds over the repository's source", () => {
    expect(noNativeTables.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    const violations = noNativeTables.check([
      {
        path: "apps/desktop/src/screens/activity/Stats.tsx",
        text: 'const a = (\n  <table className="w-full">\n    <tbody />\n  </table>\n);',
      },
    ]);
    expect(violations.length).toBe(1);
    expect(violations[0]?.message).toContain("DataTable");
    expect(violations[0]?.line).toBe(2);
  });

  it("accepts the shared components and the allowed forms", () => {
    expect(
      noNativeTables.check([
        { path: "packages/ui/src/data-table.tsx", text: "<table aria-busy={loading}>" },
        {
          path: "apps/desktop/src/a.tsx",
          text: '// never a <table> here\n<DataTable label="Runs" columns={c} rows={r} rowKey={k} />',
        },
      ]),
    ).toEqual([]);
  });
});
