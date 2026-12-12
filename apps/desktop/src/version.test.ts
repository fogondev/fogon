import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// Fogón has one version, CalVer `YYYY.M.N` (D137): the year, the month without a leading zero, and the release
// of that month from 0. It is valid SemVer, so Cargo, npm and Tauri take it as it is.
const CALVER = /^20\d{2}\.(?:[1-9]|1[0-2])\.(?:0|[1-9]\d*)$/;

const read = (path: string) => readFileSync(new URL(path, import.meta.url).pathname, "utf8");

/** The `version = "…"` of a Cargo manifest's section. */
function cargoVersion(manifest: string, section: string): string | undefined {
  const start = manifest.indexOf(`[${section}]`);
  if (start < 0) return undefined;
  const rest = manifest.slice(start + section.length + 2);
  const end = rest.search(/^\[/m);
  const body = end < 0 ? rest : rest.slice(0, end);
  return /^version\s*=\s*"([^"]+)"/m.exec(body)?.[1];
}

describe("the version", () => {
  const workspace = cargoVersion(read("../../../Cargo.toml"), "workspace.package");
  const places = {
    "apps/desktop/package.json": JSON.parse(read("../package.json")).version,
    "apps/desktop/src-tauri/tauri.conf.json": JSON.parse(read("../src-tauri/tauri.conf.json"))
      .version,
    "apps/desktop/src-tauri/Cargo.toml": cargoVersion(read("../src-tauri/Cargo.toml"), "package"),
  };

  it("is CalVer YYYY.M.N", () => {
    expect(workspace).toMatch(CALVER);
  });

  it("is the same in the app as in the workspace's crates", () => {
    expect(places).toEqual(
      Object.fromEntries(Object.keys(places).map((place) => [place, workspace])),
    );
  });

  it("is what the app shows", () => {
    expect(__FOGON_VERSION__).toBe(workspace);
  });
});
