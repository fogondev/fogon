import { describe, expect, it } from "vitest";
import { findTags, readSourceTree, stripComments } from "./scan.ts";

describe("the source walker", () => {
  it("reads the app and every package's source, and not tests or other packages' fixtures", () => {
    const paths = readSourceTree().map((file) => file.path);
    expect(paths).toContain("apps/desktop/src/main.tsx");
    expect(paths.some((path) => path.startsWith("packages/ui-tokens/src/"))).toBe(true);
    expect(paths.some((path) => path.endsWith(".test.ts"))).toBe(false);
    expect(paths.some((path) => path.startsWith("packages/design-rules/"))).toBe(false);
  });
});

describe("the JSX tag scanner", () => {
  it("reads attributes across strings, expressions and a `>` inside them, with the line", () => {
    const tags = findTags(
      '<p>\n<Button onClick={() => a > b} className="x>y" size="sm">ok</Button>',
    );
    expect(tags.map((tag) => tag.name)).toEqual(["p", "Button"]);
    expect(tags[1]?.attrs).toContain('size="sm"');
    expect(tags[1]?.line).toBe(2);
  });

  it("blanks comments but keeps line numbers", () => {
    const text = "a // <select>\n/* <select>\n */ b";
    expect(stripComments(text).split("\n").length).toBe(3);
    expect(stripComments(text)).not.toContain("select");
  });
});
