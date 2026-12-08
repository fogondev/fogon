import { describe, expect, it } from "vitest";
import { isIssueKey, isName } from "./params.ts";

describe("route parameters", () => {
  it("accepts issue keys", () => {
    for (const key of ["FOGO-152", "A-1", "AB12-1234567"]) {
      expect(isIssueKey(key), key).toBe(true);
    }
  });

  it("refuses everything else as an issue key", () => {
    for (const key of [
      "fogo-152",
      "FOGO-",
      "FOGO-12345678",
      "../x",
      "FOGO-1/2",
      "FOGO-1?x",
      "",
      undefined,
    ]) {
      expect(isIssueKey(key), String(key)).toBe(false);
    }
  });

  it("accepts names", () => {
    for (const name of ["fogon", "chief-of-staff", "a", "a1"]) {
      expect(isName(name), name).toBe(true);
    }
  });

  it("refuses names that start with a digit, end with a dash, are too long or carry path characters", () => {
    for (const name of ["1fogon", "fogon-", "Fogon", "a/b", "..", "a".repeat(64), "", undefined]) {
      expect(isName(name), String(name)).toBe(false);
    }
  });
});
