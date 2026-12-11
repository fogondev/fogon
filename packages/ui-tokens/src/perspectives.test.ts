import { describe, expect, it } from "vitest";
import tokens from "../../../design/tokens.json" with { type: "json" };
import {
  PERSPECTIVE_KEYS,
  PERSPECTIVE_NAMES,
  PERSPECTIVE_SKILLS,
  perspectiveOf,
  perspectiveOfSkill,
} from "./perspectives.ts";

describe("the perspective vocabulary", () => {
  it("has the agent and the six skills, each with a colour token", () => {
    expect([...PERSPECTIVE_KEYS].sort()).toEqual(
      ["agent", "architecture", "backend", "frontend", "infra", "qa", "security"].sort(),
    );
    for (const key of PERSPECTIVE_KEYS) {
      expect(tokens.color.perspective[key]).toMatch(/^#[0-9A-F]{6}$/);
    }
    expect(tokens.color.perspective.frontend).toBe(tokens.color.perspective.backend);
  });

  it("maps a skill name to its perspective, and a skill with none to undefined", () => {
    expect(PERSPECTIVE_SKILLS).toEqual([
      "security",
      "architecture",
      "infra",
      "frontend",
      "backend",
      "qa",
    ]);
    expect(perspectiveOfSkill("security")).toBe("security");
    expect(perspectiveOfSkill("qa")).toBe("qa");
    expect(perspectiveOfSkill("agent")).toBeUndefined();
    expect(perspectiveOfSkill("release-notes")).toBeUndefined();
  });

  it("reads a name as a perspective; anything else is unknown", () => {
    expect(perspectiveOf("agent")).toBe("agent");
    expect(perspectiveOf("infra")).toBe("infra");
    expect(perspectiveOf("ci-gate")).toBe("unknown");
    expect(perspectiveOf(undefined)).toBe("unknown");
  });

  it("names every perspective for people", () => {
    expect(PERSPECTIVE_NAMES.agent).toBe("Agent");
    expect(PERSPECTIVE_NAMES.qa).toBe("QA");
    expect(PERSPECTIVE_NAMES.unknown).toBe("Perspective");
  });
});
