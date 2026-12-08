import { describe, expect, it } from "vitest";
import budget from "../bundle-size.budget.json" with { type: "json" };
import { judge, measureDist, startupPaths } from "./bundle-size.ts";

const FIXTURE = new URL("./fixture-dist/", import.meta.url);

describe("bundle-size", () => {
  it("keeps the budget at 350 KB gzipped", () => {
    expect(budget.startupGzipKB).toBe(350);
  });

  it("reads the startup set from index.html: scripts, preloads and styles, not icons or other origins", () => {
    const html = `
      <script type="module" src="/assets/a.js"></script>
      <link rel="modulepreload" href="/assets/b.js">
      <link rel="stylesheet" href="./assets/c.css">
      <link rel="icon" href="/favicon.svg">
      <link rel="stylesheet" href="https://example.com/x.css">`;
    expect(startupPaths(html)).toEqual(["assets/a.js", "assets/b.js", "assets/c.css"]);
  });

  it("measures the startup set of a fixture dist and leaves the lazy chunk out", () => {
    const report = measureDist(FIXTURE);
    expect(report.startup.map((file) => file.path)).toEqual([
      "assets/index-a1.js",
      "assets/vendor-b2.js",
      "assets/index-c3.css",
    ]);
    expect(report.startupBytes).toBe(report.startup.reduce((sum, file) => sum + file.gzipBytes, 0));
    expect(report.largest.map((file) => file.path)).toContain("assets/lazy-d4.js");
  });

  it("passes under the budget and prints the largest files", () => {
    const verdict = judge(measureDist(FIXTURE), budget);
    expect(verdict.ok).toBe(true);
    expect(verdict.lines.join("\n")).toContain("Largest files");
  });

  it("fails above the budget, names the largest files and the fix", () => {
    const verdict = judge(measureDist(FIXTURE), { startupGzipKB: 0.1 });
    expect(verdict.ok).toBe(false);
    const text = verdict.lines.join("\n");
    expect(text).toContain("OVER BUDGET");
    expect(text).toContain("Largest files");
    expect(text).toContain("Fix:");
  });
});
