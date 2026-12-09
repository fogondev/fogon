import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { REPO_ROOT } from "./scan.ts";

const guide = readFileSync(new URL("design/ui-design.md", REPO_ROOT), "utf8");
const notice = readFileSync(new URL("NOTICE", REPO_ROOT), "utf8");
const header = guide.slice(0, guide.indexOf("-->"));
const COMMIT = "3f3965cfd08b120cba01911f2dee900a76be8e3c";

describe("design/ui-design.md", () => {
  it("carries Rakazo's copyright, the Apache-2.0 notice, the source commit and a list of changes in its header", () => {
    expect(header).toContain("Copyright Rakazo");
    expect(header).toContain("Apache License, Version 2.0");
    expect(header).toContain("https://github.com/elie222/rakazo");
    expect(header).toContain(COMMIT);
    expect(header).toContain("Changes from the original");
    expect(header).toMatch(/\n1\. /);
  });

  it("has the sections of the guide", () => {
    for (const heading of [
      "Principles",
      "Visual system",
      "Motion",
      "Components",
      "Feedback",
      "Copy",
      "The declutter pass",
      "Design rules",
    ]) {
      expect(guide, heading).toContain(`\n## ${heading}\n`);
    }
  });

  it("names Ember's animation as Fogón's difference", () => {
    expect(guide).toContain("Fogón's deliberate difference");
  });

  it("names every rule file of packages/design-rules, with a rationale row", () => {
    const rulesDir = new URL("packages/design-rules/src/rules/", REPO_ROOT);
    const rules = readdirSync(rulesDir)
      .filter((file) => file.endsWith(".test.ts"))
      .map((file) => file.replace(/\.test\.ts$/, ""));
    expect(rules.length).toBe(7);
    for (const rule of rules) {
      const row = guide.split("\n").find((line) => line.startsWith(`| \`${rule}\` |`));
      expect(row, `${rule} is missing from the guide's rule table`).toBeDefined();
      expect(
        row?.split("|").at(-2)?.trim().length ?? 0,
        `${rule} has no rationale`,
      ).toBeGreaterThan(20);
    }
  });
});

describe("NOTICE", () => {
  it("names the guide, its source and its license", () => {
    expect(notice).toContain("design/ui-design.md");
    expect(notice).toContain("https://github.com/elie222/rakazo");
    expect(notice).toContain(COMMIT);
    expect(notice).toContain("Apache License, Version 2.0");
  });
});
