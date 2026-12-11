// How many window widths the design captures cover. The full matrix feeds the design critique; a pull request's CI
// only needs each screen rendered and checked once per theme, so it sets FOGON_E2E_CAPTURES=smoke and keeps 1440.
// Loops that assert behaviour at a width (overflow, the sidebar's rail at 820) never go through this.

const SMOKE_WIDTH = 1440;

/** The widths to capture: all of `widths`, or in smoke mode only 1440 (the first one when 1440 is not listed). */
export function captureWidths<T extends number>(widths: readonly T[]): readonly T[] {
  if (process.env.FOGON_E2E_CAPTURES !== "smoke") {
    return widths;
  }
  const kept = widths.filter((width) => width === SMOKE_WIDTH);
  return kept.length > 0 ? kept : widths.slice(0, 1);
}
