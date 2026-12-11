import { describe, expect, it } from "vitest";
import tokens from "../../../design/tokens.json" with { type: "json" };
import { flattenColors, type LightPalette, type Tokens } from "./css.ts";
import light from "./light.json" with { type: "json" };
import { STATUS_KEYS, STATUSES, statusByRank } from "./status.ts";

const source = tokens as unknown as Tokens;
const palette: LightPalette = light;

describe("the status vocabulary", () => {
  it("is the closed set of six states, one label each", () => {
    expect(STATUS_KEYS).toEqual(["idle", "cooking", "waiting", "blocked", "failed", "done"]);
    expect(STATUS_KEYS.map((key) => STATUSES[key].label)).toEqual([
      "Idle",
      "Cooking",
      "Waiting on you",
      "Blocked",
      "Failed",
      "Done",
    ]);
  });

  it("gives every state a color token that exists in both themes", () => {
    const dark = new Set(flattenColors(source.color).map((entry) => entry.name));
    const lightNames = new Set(flattenColors(palette.color).map((entry) => entry.name));
    for (const key of STATUS_KEYS) {
      expect(dark.has(STATUSES[key].tone), key).toBe(true);
      expect(lightNames.has(STATUSES[key].tone), key).toBe(true);
    }
  });

  it("only animates cooking", () => {
    expect(STATUS_KEYS.filter((key) => STATUSES[key].live)).toEqual(["cooking"]);
  });

  it("sorts what needs the human first and idle last", () => {
    expect(statusByRank(["idle", "done", "cooking", "waiting", "failed", "blocked"])).toEqual([
      "waiting",
      "blocked",
      "failed",
      "cooking",
      "done",
      "idle",
    ]);
  });
});
