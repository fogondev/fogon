import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { onePrimaryPerView } from "./one-primary-per-view.ts";

describe("one-primary-per-view", () => {
  it("holds over the repository's source", () => {
    expect(onePrimaryPerView.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    const violations = onePrimaryPerView.check([
      {
        path: "apps/desktop/src/screens/x/X.tsx",
        text: '<Button variant="primary">A</Button>\n<Button variant="primary">B</Button>',
      },
    ]);
    expect(violations.length).toBeGreaterThan(0);
    for (const violation of violations) {
      expect(violation.message).toContain("keep one variant");
      expect(violation.line).toBeGreaterThan(0);
    }
  });

  it("accepts the allowed forms", () => {
    expect(
      onePrimaryPerView.check([
        {
          path: "apps/desktop/src/screens/x/X.tsx",
          text: '<Button variant="primary">A</Button>\n<Button variant="secondary">B</Button>',
        },
        {
          path: "apps/desktop/src/screens/gallery/G.tsx",
          text: '<Button variant="primary">A</Button>\n<Button variant="primary">B</Button>',
        },
      ]),
    ).toEqual([]);
  });
});
