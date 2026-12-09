import { readdirSync, readFileSync, statSync } from "node:fs";
import { describe, expect, it } from "vitest";

// FOGO-157 AC25b: one stream per window means one call site for each entry point.

const ROOT = new URL("../../../", import.meta.url).pathname;

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name: string) => {
    if (name === "node_modules" || name === "generated" || name === "dist") {
      return [];
    }
    const path = `${dir}${name}`;
    if (statSync(path).isDirectory()) {
      return sources(`${path}/`);
    }
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

function callers(pattern: RegExp): string[] {
  return [`${ROOT}apps/desktop/src/`, `${ROOT}packages/`]
    .flatMap(sources)
    .filter((file) => pattern.test(readFileSync(file, "utf8")))
    .map((file) => file.slice(ROOT.length))
    .sort();
}

describe("the one stream per window (AC25b)", () => {
  it("calls openEvents only from the stream loop", () => {
    expect(callers(/\.openEvents\(/)).toEqual(["packages/fogond-client/src/events.ts"]);
  });

  it("calls startEventStream only from the provider", () => {
    expect(callers(/(?<!function )\bstartEventStream\(/)).toEqual([
      "apps/desktop/src/app/events.tsx",
    ]);
  });
});
