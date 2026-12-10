/** Theme selection: follow the system until the human picks one, then keep the pick. */

export {
  controlHeights,
  elevations,
  layoutSizes,
  motionTokens,
  palettes,
  spaceScale,
  type TokenEntry,
  typeScale,
  zLayers,
} from "./palette.ts";

/** The theme in effect: the human's pick, else what the system prefers. */
export function resolveTheme(pick: Theme | null, systemPrefersLight: boolean): Theme {
  if (pick !== null) {
    return pick;
  }
  return systemPrefersLight ? "light" : "dark";
}

/** The storage key of the human's pick. */
export const THEME_KEY = "fogon.ui.theme";

/** A theme the human can pick. */
export type Theme = "dark" | "light";

/** The part of `Storage` the theme code needs. */
export interface ThemeStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

/** The part of `<html>` the theme code needs. */
export interface ThemeRoot {
  setAttribute(name: string, value: string): void;
  removeAttribute(name: string): void;
}

/** Whether `value` is a theme name. */
export function isTheme(value: unknown): value is Theme {
  return value === "dark" || value === "light";
}

/** The stored pick, or `null` when the human has not picked (or storage is unavailable or holds junk). */
export function readStoredTheme(storage: ThemeStorage): Theme | null {
  try {
    const value = storage.getItem(THEME_KEY);
    return isTheme(value) ? value : null;
  } catch {
    return null;
  }
}

/** Sets `data-theme` on the root; `null` removes it so the system preference applies. */
export function applyTheme(root: ThemeRoot, theme: Theme | null): void {
  if (theme === null) {
    root.removeAttribute("data-theme");
  } else {
    root.setAttribute("data-theme", theme);
  }
}

/** Applies the stored pick at start. With no pick the attribute stays off and `prefers-color-scheme` decides. */
export function initTheme(root: ThemeRoot, storage: ThemeStorage): void {
  applyTheme(root, readStoredTheme(storage));
}

/** Applies and stores the human's pick. A storage failure still applies the theme for this session. */
export function pickTheme(root: ThemeRoot, storage: ThemeStorage, theme: Theme): void {
  applyTheme(root, theme);
  try {
    storage.setItem(THEME_KEY, theme);
  } catch {
    // Storage may be unavailable; the pick then lasts until reload.
  }
}
