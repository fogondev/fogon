import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noNativeDateInputs } from "./no-native-date-inputs.ts";

describe("no-native-date-inputs", () => {
  it("holds over the repository's source", () => {
    expect(noNativeDateInputs.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const text of [
      '<input type="date" value={day} />',
      "<Input type='datetime-local' />",
      '<Input size="sm" type={"time"} />',
      '<input type="month" />',
      '<input type="week" />',
    ]) {
      const violations = noNativeDateInputs.check([
        { path: "apps/desktop/src/screens/activity/Activity.tsx", text },
      ]);
      expect(violations.length, text).toBe(1);
      expect(violations[0]?.message).toContain("DateRangePicker");
      expect(violations[0]?.line).toBe(1);
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      noNativeDateInputs.check([
        {
          path: "apps/desktop/src/a.tsx",
          text: '// not <input type="date">\n<Input type="search" />\n<DateRangePicker label="Dates" value={v} onChange={set} />',
        },
      ]),
    ).toEqual([]);
  });
});
