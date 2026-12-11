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

describe("fonts", () => {
  it("names the families the bundled @fontsource-variable packages register first", () => {
    expect(source.font.sans?.startsWith('"Inter Variable", Inter,')).toBe(true);
    expect(source.font.mono?.startsWith('"JetBrains Mono Variable", "JetBrains Mono",')).toBe(true);
    expect(css).toContain('--fogon-font-sans: "Inter Variable", Inter,');
    expect(css).toContain('--fogon-font-mono: "JetBrains Mono Variable", "JetBrains Mono",');
  });
});

describe("layout, depth and motion tokens", () => {
  it("has the 4 px spacing scale and maps Tailwind's spacing unit to it", () => {
    expect(source["space-unit"]).toBe(4);
    for (const [key, value] of Object.entries(source.space)) {
      expect(css).toContain(`--fogon-space-${key}: ${value}px;`);
      // Each named step is the Tailwind step of the same name: `p-3` is `space-3`.
      expect(value).toBe(Number(key.replace("-", ".")) * 4);
    }
    expect(css).toContain("--fogon-space-unit: 4px;");
    expect(css).toContain("--spacing: var(--fogon-space-unit);");
  });

  it("has the page, sidebar, header and row sizes", () => {
    for (const name of [
      "page-max",
      "page-max-reading",
      "page-max-focus",
      "sidebar-width",
      "sidebar-width-min",
      "sidebar-width-max",
      "sidebar-rail",
      "aside-width",
      "aside-width-wide",
      "header-height",
      "row-height",
      "row-height-two-line",
      "window-min-width",
      "window-min-height",
    ]) {
      const value = source.layout[name];
      expect(value, name).toBeTypeOf("number");
      expect(css).toContain(`--fogon-${name}: ${value}px;`);
    }
  });

  it("widens the page gutter at each window breakpoint", () => {
    const { narrow, medium, wide } = source["page-gutter"];
    expect([narrow, medium, wide]).toEqual([16, 24, 32]);
    expect(block(":root {")).toContain(`--fogon-page-gutter: ${narrow}px;`);
    expect(css).toContain(
      `@media (min-width: ${source.breakpoint.medium}px) {\n  :root {\n    --fogon-page-gutter: ${medium}px;`,
    );
    expect(css).toContain(
      `@media (min-width: ${source.breakpoint.wide}px) {\n  :root {\n    --fogon-page-gutter: ${wide}px;`,
    );
    for (const [key, value] of Object.entries(source.breakpoint)) {
      expect(css).toContain(`--breakpoint-${key}: ${value}px;`);
    }
  });

  it("has elevations as Tailwind shadows that follow the theme's shadow color", () => {
    expect(Object.keys(source.elevation)).toEqual(["raised", "overlay", "dialog", "paper"]);
    expect(css).toContain("--shadow-*: initial;");
    for (const [key, value] of Object.entries(source.elevation)) {
      expect(value).toContain("var(--fogon-color-shadow)");
      expect(css).toContain(`--fogon-elevation-${key}: ${value};`);
      expect(css).toContain(`--shadow-${key}: var(--fogon-elevation-${key});`);
    }
  });

  it("stacks the z layers in their declared order", () => {
    const layers = Object.entries(source.z);
    expect(layers.map(([name]) => name)).toEqual([
      "base",
      "sticky",
      "rail-overlay",
      "sheet",
      "dialog",
      "popover",
      "toast",
      "tooltip",
    ]);
    const values = layers.map(([, value]) => value);
    expect([...values].sort((a, b) => a - b)).toEqual(values);
    expect(new Set(values).size).toBe(values.length);
    for (const [key, value] of layers) {
      expect(css).toContain(`--fogon-z-${key}: ${value};`);
    }
  });

  it("keeps UI durations in the 100-200 ms band, eased out by default", () => {
    expect(Object.keys(source.duration)).toEqual(["fast", "base", "slow"]);
    for (const [key, value] of Object.entries(source.duration)) {
      expect(value).toBeGreaterThanOrEqual(100);
      expect(value).toBeLessThanOrEqual(200);
      expect(css).toContain(`--fogon-duration-${key}: ${value}ms;`);
    }
    expect(source.ease.out).toMatch(/^cubic-bezier\(/);
    for (const [key, value] of Object.entries(source.ease)) {
      expect(css).toContain(`--fogon-ease-${key}: ${value};`);
      expect(css).toContain(`--ease-${key}: var(--fogon-ease-${key});`);
    }
    expect(css).toContain("--default-transition-duration: var(--fogon-duration-base);");
    expect(css).toContain("--default-transition-timing-function: var(--fogon-ease-out);");
  });

  it("has the browser-surface colors in both themes", () => {
    for (const colors of [source.color, palette.color]) {
      const names = flattenColors(colors).map((entry) => entry.name);
      for (const name of [
        "ui-selection",
        "ui-scrollbar-thumb",
        "ui-scrollbar-thumb-hover",
        "ui-caret",
        "ui-hover",
        "ui-skeleton",
        "shadow",
      ]) {
        expect(names).toContain(name);
      }
    }
  });
});

/** `#rrggbbaa` laid over an opaque `#rrggbb`, as the screen shows it. */
function over(ink: string, surface: string): string {
  const alpha = Number.parseInt(ink.slice(7, 9), 16) / 255;
  const channel = (start: number) => {
    const top = Number.parseInt(ink.slice(start, start + 2), 16);
    const bottom = Number.parseInt(surface.slice(start, start + 2), 16);
    return Math.round(top * alpha + bottom * (1 - alpha))
      .toString(16)
      .padStart(2, "0");
  };
  return `#${channel(1)}${channel(3)}${channel(5)}`;
}

describe("Andrew's reference (design/critique/reference-study.md, 5.1)", () => {
  it("has the reference's sizes: titles 22/26/34, controls 24/32/36/40/48, rows 40, the 64 px bar, asides 360/400", () => {
    expect(source["font-size"]).toMatchObject({ body: 14, title: 22, heading: 26, display: 34 });
    expect(source["control-height"]).toEqual({ xs: 24, sm: 32, default: 36, lg: 40, xl: 48 });
    expect(source.layout).toMatchObject({
      "row-height": 40,
      "header-height": 64,
      "aside-width": 360,
      "aside-width-wide": 400,
      "page-max": 2240,
      // A page about one thing (the pass, a station) and its aside make one frame: the reference boards' 1440.
      "page-max-focus": 1440,
    });
    expect(source.radius).toMatchObject({ control: 12, card: 16, panel: 18, item: 10, tag: 8 });
    expect(source.breakpoint.ultra).toBe(1600);
  });

  it("has the kicker's and the titles' tracking as Tailwind tracking utilities", () => {
    expect(source.tracking).toEqual({ kicker: "0.12em", title: "-0.01em", display: "-0.02em" });
    for (const [key, value] of Object.entries(source.tracking)) {
      expect(css).toContain(`--fogon-tracking-${key}: ${value};`);
      expect(css).toContain(`--tracking-${key}: var(--fogon-tracking-${key});`);
    }
  });

  it("has the brand glows as gradients over a themed color, the hearth at half strength in the light theme and the lamp at two-thirds", () => {
    // The lamp's light, its beam down to the pass and the pool it leaves on the first order, and the hearth.
    expect(Object.keys(source.glow)).toEqual(["lamp", "hearth", "beam", "pool"]);
    const colorOf: Record<string, string> = {
      lamp: "lamp",
      hearth: "hearth",
      beam: "lamp",
      pool: "lamp",
    };
    for (const [key, value] of Object.entries(source.glow)) {
      expect(value).toContain(`var(--fogon-color-glow-${colorOf[key]})`);
      expect(css).toContain(`--fogon-glow-${key}: ${value};`);
    }
    const alpha = (colors: Tokens["color"], name: string) =>
      Number.parseInt(
        (flattenColors(colors).find((entry) => entry.name === name)?.value ?? "").slice(7, 9),
        16,
      );
    expect(
      Math.abs(alpha(palette.color, "glow-hearth") * 2 - alpha(source.color, "glow-hearth")),
    ).toBeLessThanOrEqual(1);
    // The lamp, its beam and its pool read as one object on the warm light background too (LT-1).
    expect(
      Math.abs(alpha(palette.color, "glow-lamp") * 3 - alpha(source.color, "glow-lamp") * 2),
    ).toBeLessThanOrEqual(2);
  });

  it("has the new surfaces, lines, the fire tint and the focus color in both themes", () => {
    for (const colors of [source.color, palette.color]) {
      const names = flattenColors(colors).map((entry) => entry.name);
      for (const name of [
        "surface-aside",
        "surface-well",
        "surface-bubble",
        "surface-paper",
        "ink-on-paper",
        "line-divider",
        "line-control",
        "line-hot",
        "line-paper",
        "fire-tint",
        "fire-highlight",
        "focus",
      ]) {
        expect(names).toContain(name);
      }
    }
  });

  for (const [theme, colors] of [
    ["dark", source.color],
    ["light", palette.color],
  ] as const) {
    it(`keeps the focus ring at 3:1 and the highlight at 4.5:1 on its tint (${theme})`, () => {
      const byName = new Map(flattenColors(colors).map((entry) => [entry.name, entry.value]));
      const color = (name: string) => byName.get(name) ?? "";
      for (const surface of ["surface-background", "surface-card", "surface-sidebar"]) {
        expect(contrast(color("focus"), color(surface))).toBeGreaterThanOrEqual(3);
        const tint = over(color("fire-tint"), color(surface));
        expect(contrast(color("fire-highlight"), tint)).toBeGreaterThanOrEqual(4.5);
      }
      expect(contrast(color("ink-on-paper"), color("surface-paper"))).toBeGreaterThanOrEqual(4.5);
    });
  }
});

describe("hover and loading fills", () => {
  // Round 2 of the critique: the row hover was a 1-2 % step on a dark card and the skeleton bars barely showed.
  for (const [theme, colors] of [
    ["dark", source.color],
    ["light", palette.color],
  ] as const) {
    it(`step visibly off the card (${theme})`, () => {
      const byName = new Map(flattenColors(colors).map((entry) => [entry.name, entry.value]));
      const card = byName.get("surface-card") ?? "";
      const hover = contrast(over(byName.get("ui-hover") ?? "", card), card);
      const skeleton = contrast(over(byName.get("ui-skeleton") ?? "", card), card);
      expect(hover).toBeGreaterThanOrEqual(1.05);
      // The skeleton is a shape, not a hint: clearly stronger than the hover.
      expect(skeleton).toBeGreaterThanOrEqual(1.1);
      expect(skeleton).toBeGreaterThan(hover);
    });
  }
});

describe("contrast (WCAG 4.5:1)", () => {
  const surfaces = [
    "surface-background",
    "surface-sidebar",
    "surface-card",
    "surface-raised",
    "surface-aside",
    "surface-well",
    "surface-bubble",
  ];
  const textTokens = [
    "ink-foreground",
    "ink-muted",
    "ink-faint",
    "fire-highlight",
    "perspective-agent",
    "perspective-security",
    "perspective-architecture",
    "perspective-infra",
    "perspective-frontend",
    "perspective-backend",
    "perspective-qa",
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
