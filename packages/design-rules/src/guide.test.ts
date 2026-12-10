import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { REPO_ROOT } from "./scan.ts";

const guide = readFileSync(new URL("design/ui-design.md", REPO_ROOT), "utf8");
const notice = readFileSync(new URL("NOTICE", REPO_ROOT), "utf8");
const header = guide.slice(0, guide.indexOf("-->"));
const COMMIT = "3f3965cfd08b120cba01911f2dee900a76be8e3c";

/** The names `packages/ui/src/index.ts` exports, split into values (components, helpers, constants) and types. */
function uiExports(): { values: string[]; types: string[] } {
  const index = readFileSync(new URL("packages/ui/src/index.ts", REPO_ROOT), "utf8");
  const values: string[] = [];
  const types: string[] = [];
  for (const block of index.matchAll(/export (type )?\{([^}]*)\}/g)) {
    const typeOnly = block[1] !== undefined;
    for (const raw of (block[2] ?? "").split(",")) {
      const entry = raw.trim();
      if (entry === "") {
        continue;
      }
      if (typeOnly || entry.startsWith("type ")) {
        types.push(entry.replace(/^type /, ""));
      } else {
        values.push(entry);
      }
    }
  }
  return { values, types };
}

/** The text of one `## <heading>` section of the guide, up to the next `## `. */
function section(heading: string): string {
  const start = guide.indexOf(`\n## ${heading}\n`);
  if (start < 0) {
    return "";
  }
  const end = guide.indexOf("\n## ", start + heading.length + 4);
  return guide.slice(start, end < 0 ? undefined : end);
}

/** The catalog's rows: the backticked names of the first cell and of the gallery (last) cell. */
function catalogRows(): { names: string[]; fixtures: string[] }[] {
  const ticked = (cell: string) => [...cell.matchAll(/`([^`]+)`/g)].map((m) => m[1] ?? "");
  return section("Component catalog")
    .split("\n")
    .filter((line) => line.startsWith("| `"))
    .map((line) => {
      const cells = line.split("|");
      return { names: ticked(cells[1] ?? ""), fixtures: ticked(cells.at(-2) ?? "") };
    });
}

/** The gallery's fixture names (`/dev/gallery/components?fixture=<name>`). */
function galleryFixtures(): Set<string> {
  const names = new Set<string>();
  for (const file of ["ComponentsPage.tsx", "DataFixtures.tsx", "PatternFixtures.tsx"]) {
    const text = readFileSync(
      new URL(`apps/desktop/src/screens/gallery/${file}`, REPO_ROOT),
      "utf8",
    );
    for (const match of text.matchAll(/^ {2}"?([a-z][a-z0-9-]*)"?: *\(/gm)) {
      names.add(match[1] ?? "");
    }
  }
  return names;
}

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
      "Build a new screen",
      "Component catalog",
    ]) {
      expect(guide, heading).toContain(`\n## ${heading}\n`);
    }
  });

  it("catalogs every value @fogon/ui exports exactly once, and nothing it does not export", () => {
    const { values } = uiExports();
    expect(values.length).toBeGreaterThan(50);
    const named = catalogRows().flatMap((row) => row.names);
    for (const value of values) {
      expect(
        named.filter((name) => name === value).length,
        `${value} must be named in exactly one catalog row`,
      ).toBe(1);
    }
    for (const name of named) {
      expect(values, `${name} is in the catalog but not exported by @fogon/ui`).toContain(name);
    }
  });

  it("mentions every exported type that is not a component's props in the catalog", () => {
    const catalog = section("Component catalog");
    for (const type of uiExports().types.filter((name) => !name.endsWith("Props"))) {
      expect(catalog, `${type} is not mentioned in the catalog`).toContain(`\`${type}\``);
    }
  });

  it("points every catalog row at gallery fixtures that exist", () => {
    const fixtures = galleryFixtures();
    expect(fixtures.size).toBeGreaterThan(40);
    for (const row of catalogRows()) {
      for (const fixture of row.fixtures) {
        expect(fixtures, `${row.names.join(", ")}: no gallery fixture "${fixture}"`).toContain(
          fixture,
        );
      }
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
    expect(rules.length).toBe(16);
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
