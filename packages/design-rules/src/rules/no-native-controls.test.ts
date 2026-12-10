import { describe, expect, it } from "vitest";
import { readSourceTree } from "../scan.ts";
import { noNativeControls } from "./no-native-controls.ts";

describe("no-native-controls", () => {
  it("holds over the repository's source", () => {
    expect(noNativeControls.check(readSourceTree())).toEqual([]);
  });

  it("fails a fixture that breaks it, and the message names the fix", () => {
    for (const [text, fix] of [
      ['<button type="button" onClick={go}>Go</button>', "Button"],
      ["<input value={q} onChange={set} />", "SearchInput"],
      ["<textarea rows={3} />", "Textarea"],
    ] as const) {
      const violations = noNativeControls.check([
        { path: "apps/desktop/src/screens/service/Service.tsx", text },
      ]);
      expect(violations.length, text).toBe(1);
      expect(violations[0]?.message).toContain(fix);
      expect(violations[0]?.message).toContain("@fogon/ui");
      expect(violations[0]?.line).toBe(1);
    }
  });

  it("accepts the shared components and the allowed forms", () => {
    expect(
      noNativeControls.check([
        { path: "packages/ui/src/button.tsx", text: "<button type={type} {...props} />" },
        {
          path: "apps/desktop/src/a.tsx",
          text: '// a <button> in a comment\n<Button size="sm">Go</Button>\n<Input size="sm" />\n<Textarea />',
        },
      ]),
    ).toEqual([]);
  });
});
