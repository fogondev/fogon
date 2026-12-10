import { describe, expect, it } from "vitest";
import { actionParts, editCounts } from "./actions.tsx";

// The daemon writes every action line from a fixed template (crates/fogon-core/src/line/domain/summarizer.rs);
// the screen splits the verb from its object so the object can be shown in mono.
describe("actionParts", () => {
  it.each([
    ["Read src/a.rs", "read", "Read", "src/a.rs", "path"],
    ["Edited apps/site/Hero.astro", "edit", "Edited", "apps/site/Hero.astro", "path"],
    ["Wrote docs/a b.md", "edit", "Wrote", "docs/a b.md", "path"],
    ["Ran pnpm", "run", "Ran", "pnpm", "command"],
    ["Used fogon-memory recall", "tool", "Used", "fogon-memory recall", "command"],
    ["Used Skill", "tool", "Used", "Skill", "command"],
  ])("splits %j into its verb and its object", (text, kind, verb, object, objectKind) => {
    expect(actionParts(text)).toEqual({ kind, verb, object, objectKind });
  });

  it.each([
    ["Read a file", "read"],
    ["Edited a file", "edit"],
    ["Wrote a file", "edit"],
    ["Ran a command", "run"],
    ["Used a tool", "tool"],
    ["Searched the code", "search"],
    ["Started a helper", "helper"],
  ])("keeps %j whole: it names no object", (text, kind) => {
    expect(actionParts(text)).toEqual({ kind, verb: text, object: null, objectKind: null });
  });

  it.each(["step 4", "", "Read", "Ranpnpm", "Edited  "])(
    "keeps a line it does not know (%j) whole",
    (text) => {
      expect(actionParts(text)).toEqual({
        kind: "other",
        verb: text,
        object: null,
        objectKind: null,
      });
    },
  );
});

describe("editCounts", () => {
  it("counts the edits and writes of each path, not its reads", () => {
    const counts = editCounts([
      "Edited src/main.rs",
      "Read src/main.rs",
      "Wrote src/main.rs",
      "Edited docs/a.md",
      "Edited a file",
      "Ran cargo",
    ]);
    expect(counts.get("src/main.rs")).toBe(2);
    expect(counts.get("docs/a.md")).toBe(1);
    expect(counts.has("a file")).toBe(false);
    expect(counts.size).toBe(2);
  });
});
