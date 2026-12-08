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
