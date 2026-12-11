import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { REPO_ROOT } from "./scan.ts";

// The shared components' motion (design/ui-design.md, "Motion"): every animation keeps a reduced-motion rule.
const css = readFileSync(new URL("packages/ui/src/ui.css", REPO_ROOT), "utf8");

/** The rules inside every `prefers-reduced-motion: reduce` block, joined. */
function reducedRules(): string {
  const marker = "@media (prefers-reduced-motion: reduce)";
  const blocks: string[] = [];
  let at = css.indexOf(marker);
  while (at !== -1) {
    let depth = 0;
    let end = css.indexOf("{", at);
    for (let i = end; i < css.length; i++) {
      if (css[i] === "{") depth++;
      if (css[i] === "}" && --depth === 0) {
        end = i;
        break;
      }
    }
    blocks.push(css.slice(at, end));
    at = css.indexOf(marker, end);
  }
  return blocks.join("\n");
}

describe("the motion of state changes and the side panel", () => {
  it("slides the side panel 8 px in over the base duration, and only fades it with reduced motion", () => {
    expect(css).toMatch(/@keyframes fogon-panel-in\s*{[^}]*translateX\(8px\)/);
    expect(css).toMatch(
      /\.fogon-panel\s*{\s*animation: fogon-panel-in var\(--fogon-duration-base\) var\(--fogon-ease-out\)/,
    );
    expect(reducedRules()).toMatch(/\.fogon-panel\s*{[^}]*animation-name: fogon-fade-in/);
  });

  it("fades a changed row's ember fill out over three slow durations, and holds it still with reduced motion", () => {
    expect(css).toContain("calc(var(--fogon-duration-slow) * 3)");
    expect(css).toMatch(
      /@keyframes fogon-row-changed\s*{\s*from\s*{[^}]*var\(--fogon-color-primary\)/,
    );
    expect(reducedRules()).toMatch(/\.fogon-row-changed[^{]*{[^}]*steps\(1/);
  });
});
