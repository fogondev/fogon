/** Design tokens to CSS: pure functions, run by `src/generate.ts` and checked by the tests. */

/** A group of colors: a hex string, or a named group of them. */
export type ColorGroup = { [name: string]: string | ColorGroup };

/** The shape of `design/tokens.json` that the generator reads. */
export interface Tokens {
  color: ColorGroup;
  font: Record<string, string>;
  "font-size": Record<string, number>;
  /** Letter spacing of the kicker (mono caps section labels) and of the titles. */
  tracking: Record<string, string>;
  "control-height": Record<string, number>;
  radius: Record<string, number>;
  /** The spacing base in px: Tailwind's `p-3` is three units. */
  "space-unit": number;
  /** The allowed spacing steps, named as the Tailwind step (`1-5` is `1.5`), in px. */
  space: Record<string, number>;
  /** Page, sidebar, header, row and window sizes in px. */
  layout: Record<string, number>;
  /** Window widths in px where the layout changes. */
  breakpoint: Record<"medium" | "rail" | "wide" | "ultra", number>;
  /** The page's horizontal padding below `medium`, from `medium` and from `wide`, in px. */
  "page-gutter": Record<"narrow" | "medium" | "wide", number>;
  /** Box shadows for what floats above the page; cards stay flat. */
  elevation: Record<string, string>;
  /** The brand glows (the pass's lamp, the Welcome hearth) as radial gradients; brand moments only. */
  glow: Record<string, string>;
  /** Stacking layers, lowest first. */
  z: Record<string, number>;
  /** Easing curves of UI transitions. */
  ease: Record<string, string>;
  /** UI transition durations in ms (100–200). */
  duration: Record<string, number>;
  motion: Record<string, string>;
}

/** The light palette: the same color tree as the dark one. */
export interface LightPalette {
  color: ColorGroup;
}

/** One flat entry of a color tree: the token name (`surface-background`) and its value. */
export interface ColorEntry {
  name: string;
  value: string;
}

/** Flattens a color tree depth first, joining the path with `-`. */
export function flattenColors(group: ColorGroup, prefix = ""): ColorEntry[] {
  const entries: ColorEntry[] = [];
  for (const [key, value] of Object.entries(group)) {
    const name = prefix === "" ? key : `${prefix}-${key}`;
    if (typeof value === "string") {
      entries.push({ name, value });
    } else {
      entries.push(...flattenColors(value, name));
    }
  }
  return entries;
}

/** The CSS variable that holds a color token. */
export function colorVar(name: string): string {
  return `--fogon-color-${name}`;
}

function declarations(entries: ColorEntry[], indent: string): string {
  return entries.map((entry) => `${indent}${colorVar(entry.name)}: ${entry.value};`).join("\n");
}

function rows(prefix: string, values: Record<string, number | string>, unit = ""): string[] {
  return Object.entries(values).map(([key, value]) => `  ${prefix}-${key}: ${value}${unit};`);
}

/** The whole `tokens.css`: variables for both themes plus the Tailwind theme that maps utilities to them. */
export function generateTokensCss(tokens: Tokens, light: LightPalette): string {
  const dark = flattenColors(tokens.color);
  const lightEntries = flattenColors(light.color);
  const common = [
    ...rows("--fogon-font", tokens.font),
    ...rows("--fogon-font-size", tokens["font-size"], "px"),
    ...rows("--fogon-tracking", tokens.tracking),
    ...rows("--fogon-control-height", tokens["control-height"], "px"),
    ...rows("--fogon-radius", tokens.radius, "px"),
    `  --fogon-space-unit: ${tokens["space-unit"]}px;`,
    ...rows("--fogon-space", tokens.space, "px"),
    ...Object.entries(tokens.layout).map(([key, value]) => `  --fogon-${key}: ${value}px;`),
    `  --fogon-page-gutter: ${tokens["page-gutter"].narrow}px;`,
    ...rows("--fogon-elevation", tokens.elevation),
    ...rows("--fogon-glow", tokens.glow),
    ...rows("--fogon-z", tokens.z),
    ...rows("--fogon-ease", tokens.ease),
    ...rows("--fogon-duration", tokens.duration, "ms"),
    ...Object.entries(tokens.motion).map(
      ([key, value]) => `  --fogon-motion-${key}: ${JSON.stringify(value)};`,
    ),
  ];
  const theme = [
    "  --color-*: initial;",
    ...dark.map((entry) => `  --color-${entry.name}: var(${colorVar(entry.name)});`),
    "  --text-*: initial;",
    ...Object.keys(tokens["font-size"]).map(
      (key) => `  --text-${key}: var(--fogon-font-size-${key});`,
    ),
    ...Object.keys(tokens.font).map((key) => `  --font-${key}: var(--fogon-font-${key});`),
    ...Object.keys(tokens.tracking).map(
      (key) => `  --tracking-${key}: var(--fogon-tracking-${key});`,
    ),
    "  --radius-*: initial;",
    ...Object.keys(tokens.radius).map((key) => `  --radius-${key}: var(--fogon-radius-${key});`),
    "  --spacing: var(--fogon-space-unit);",
    "  --shadow-*: initial;",
    ...Object.keys(tokens.elevation).map(
      (key) => `  --shadow-${key}: var(--fogon-elevation-${key});`,
    ),
    ...Object.keys(tokens.ease).map((key) => `  --ease-${key}: var(--fogon-ease-${key});`),
    "  --default-transition-duration: var(--fogon-duration-base);",
    "  --default-transition-timing-function: var(--fogon-ease-out);",
    ...rows("--breakpoint", tokens.breakpoint, "px"),
  ];
  const gutter = (breakpoint: "medium" | "wide") =>
    [
      `@media (min-width: ${tokens.breakpoint[breakpoint]}px) {`,
      "  :root {",
      `    --fogon-page-gutter: ${tokens["page-gutter"][breakpoint]}px;`,
      "  }",
      "}",
      "",
    ].join("\n");
  return [
    "/* Generated by packages/ui-tokens/src/generate.ts from design/tokens.json and src/light.json. Do not edit. */",
    "",
    ":root {",
    ...common,
    "}",
    "",
    gutter("medium"),
    gutter("wide"),
    ':root,\n:root[data-theme="dark"] {',
    "  color-scheme: dark;",
    declarations(dark, "  "),
    "}",
    "",
    "@media (prefers-color-scheme: light) {",
    "  :root:not([data-theme]) {",
    "    color-scheme: light;",
    declarations(lightEntries, "    "),
    "  }",
    "}",
    "",
    ':root[data-theme="light"] {',
    "  color-scheme: light;",
    declarations(lightEntries, "  "),
    "}",
    "",
    "@theme inline {",
    ...theme,
    "}",
    "",
  ].join("\n");
}

/** The relative luminance of a `#rrggbb` color (WCAG 2.x). */
export function luminance(hex: string): number {
  const channels = [1, 3, 5].map((start) => {
    const value = Number.parseInt(hex.slice(start, start + 2), 16) / 255;
    return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  const [red = 0, green = 0, blue = 0] = channels;
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

/** The WCAG contrast ratio between two `#rrggbb` colors. */
export function contrast(a: string, b: string): number {
  const [high, low] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return ((high ?? 0) + 0.05) / ((low ?? 0) + 0.05);
}
