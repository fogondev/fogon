import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import tokens from "../../../design/tokens.json" with { type: "json" };
import {
  colorVar,
  contrast,
  flattenColors,
  generateTokensCss,
  type LightPalette,
  type Tokens,
} from "./css.ts";
import light from "./light.json" with { type: "json" };

const source = tokens as unknown as Tokens;
const palette: LightPalette = light;
const css = generateTokensCss(source, palette);

/** The text of the CSS block that starts at `opener`. */
function block(opener: string): string {
  const start = css.indexOf(opener);
  expect(start, `${opener} block`).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf("\n}", start));
}

describe("generated tokens.css", () => {
  it("matches the checked-in file (run `node src/generate.ts` after changing a token)", () => {
    const checkedIn = readFileSync(new URL("./generated/tokens.css", import.meta.url), "utf8");
    expect(checkedIn).toBe(css);
  });

  it("has every color as a variable with its value in both themes", () => {
    const dark = block(':root,\n:root[data-theme="dark"] {');
    const lightBlock = block(':root[data-theme="light"] {');
    for (const entry of flattenColors(source.color)) {
      expect(dark).toContain(`${colorVar(entry.name)}: ${entry.value};`);
    }
    for (const entry of flattenColors(palette.color)) {
      expect(lightBlock).toContain(`${colorVar(entry.name)}: ${entry.value};`);
    }
  });

  it("gives the light palette exactly the dark palette's token names", () => {
    const names = (colors: Tokens["color"]) => flattenColors(colors).map((entry) => entry.name);
    expect(names(palette.color)).toEqual(names(source.color));
  });

  it("follows the system with no pick, and a pick wins over the system", () => {
    expect(css).toContain("@media (prefers-color-scheme: light) {\n  :root:not([data-theme]) {");
    expect(css).toContain(':root[data-theme="light"] {');
    expect(css).toContain(':root[data-theme="dark"] {');
  });

  it("has every font size, control height, radius, font family and motion token", () => {
    for (const [key, value] of Object.entries(source["font-size"])) {
      expect(css).toContain(`--fogon-font-size-${key}: ${value}px;`);
    }
    for (const [key, value] of Object.entries(source["control-height"])) {
      expect(css).toContain(`--fogon-control-height-${key}: ${value}px;`);
    }
    for (const [key, value] of Object.entries(source.radius)) {
      expect(css).toContain(`--fogon-radius-${key}: ${value}px;`);
    }
    for (const [key, value] of Object.entries(source.font)) {
      expect(css).toContain(`--fogon-font-${key}: ${value};`);
    }
    for (const [key, value] of Object.entries(source.motion)) {
      expect(css).toContain(`--fogon-motion-${key}: ${JSON.stringify(value)};`);
    }
  });

  it("removes Tailwind's default text sizes and colors", () => {
    expect(css).toContain("--text-*: initial;");
    expect(css).toContain("--color-*: initial;");
  });
});

describe("contrast (WCAG 4.5:1)", () => {
  const surfaces = ["surface-background", "surface-sidebar", "surface-card", "surface-raised"];
  const textTokens = [
    "ink-foreground",
    "ink-muted",
    "ink-faint",
    "role-chief-of-staff",
    "role-architect",
    "role-developer",
    "role-devops",
    "role-ciso",
    "status-success",
    "status-warning",
    "status-destructive",
    "status-running",
    "status-waiting",
    "status-failed",
    "status-completed",
  ];

  for (const [theme, colors] of [
    ["dark", source.color],
    ["light", palette.color],
  ] as const) {
    it(`reaches 4.5:1 for every text and icon token on every surface (${theme})`, () => {
      const byName = new Map(flattenColors(colors).map((entry) => [entry.name, entry.value]));
      const color = (name: string): string => {
        const value = byName.get(name);
        if (value === undefined) {
          throw new Error(`missing token ${name}`);
        }
        return value;
      };
      const failures: string[] = [];
      for (const text of textTokens) {
        for (const surface of surfaces) {
          const ratio = contrast(color(text), color(surface));
          if (ratio < 4.5) {
            failures.push(`${text} on ${surface}: ${ratio.toFixed(2)}:1`);
          }
        }
      }
      const onPrimary = contrast(color("primary-foreground"), color("primary"));
      if (onPrimary < 4.5) {
        failures.push(`primary-foreground on primary: ${onPrimary.toFixed(2)}:1`);
      }
      expect(failures).toEqual([]);
    });
  }
});
