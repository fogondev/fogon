/** The palettes, type scale and control heights as data, for the gallery's tokens page. */
import tokens from "../../../design/tokens.json" with { type: "json" };
import { type ColorEntry, flattenColors, type LightPalette, type Tokens } from "./css.ts";
import light from "./light.json" with { type: "json" };

const source = tokens as unknown as Tokens;
const lightPalette: LightPalette = light;

/** Every color token with its value, per theme. */
export const palettes: Record<"dark" | "light", ColorEntry[]> = {
  dark: flattenColors(source.color),
  light: flattenColors(lightPalette.color),
};

/** The type scale: token name and size in px. */
export const typeScale: { name: string; px: number }[] = Object.entries(source["font-size"]).map(
  ([name, px]) => ({ name, px }),
);

/** The control heights: token name and height in px. */
export const controlHeights: { name: string; px: number }[] = Object.entries(
  source["control-height"],
).map(([name, px]) => ({ name, px }));

/** A named token and its value, for the gallery's tokens page. */
export interface TokenEntry {
  name: string;
  value: string;
}

/** The spacing steps, smallest first, with their px. */
export const spaceScale: { name: string; px: number }[] = Object.entries(source.space)
  .map(([name, px]) => ({ name: name.replace("-", "."), px }))
  .sort((a, b) => a.px - b.px);

/** Page, sidebar, header, row and window sizes, and the page gutter per breakpoint. */
export const layoutSizes: TokenEntry[] = [
  ...Object.entries(source.layout).map(([name, px]) => ({ name, value: `${px}px` })),
  ...Object.entries(source["page-gutter"]).map(([name, px]) => ({
    name: `page-gutter (${name})`,
    value: `${px}px`,
  })),
  ...Object.entries(source.breakpoint).map(([name, px]) => ({
    name: `breakpoint ${name}`,
    value: `≥ ${px}px`,
  })),
];

/** The elevation names (`shadow-<name>`), lowest first. */
export const elevations: string[] = Object.keys(source.elevation);

/** The z layers, lowest first. */
export const zLayers: TokenEntry[] = Object.entries(source.z).map(([name, value]) => ({
  name,
  value: String(value),
}));

/** The UI transition durations and curves. */
export const motionTokens: TokenEntry[] = [
  ...Object.entries(source.duration).map(([name, ms]) => ({
    name: `duration-${name}`,
    value: `${ms}ms`,
  })),
  ...Object.entries(source.ease).map(([name, value]) => ({ name: `ease-${name}`, value })),
];
