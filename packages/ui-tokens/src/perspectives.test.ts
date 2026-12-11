import { describe, expect, it } from "vitest";
import tokens from "../../../design/tokens.json";
import { ROLE_KEYS, ROLE_NAMES, stationRole } from "./roles.ts";

describe("the role vocabulary", () => {
  it("has the v1 brigade, the CI gate and the legacy stations, each with a colour token", () => {
    expect([...ROLE_KEYS].sort()).toEqual(
      ["architect", "chief-of-staff", "ci-gate", "ciso", "developer", "devops", "qa"].sort(),
    );
    for (const key of ROLE_KEYS) {
      expect(tokens.color.role[key]).toMatch(/^#[0-9A-F]{6}$/);
    }
  });

  it("finds the CI gate by its agent name first, then the role; anything else is unknown", () => {
    expect(stationRole("devops", "ci-gate")).toBe("ci-gate");
    expect(stationRole("ci-gate")).toBe("ci-gate");
    expect(stationRole("devops", "deployer")).toBe("devops");
    expect(stationRole("qa")).toBe("qa");
    expect(stationRole("release-manager")).toBe("unknown");
    expect(stationRole(undefined)).toBe("unknown");
  });

  it("names every role for people", () => {
    expect(ROLE_NAMES["chief-of-staff"]).toBe("Chief of Staff");
    expect(ROLE_NAMES["ci-gate"]).toBe("CI gate");
    expect(ROLE_NAMES.unknown).toBe("Station");
  });
});
