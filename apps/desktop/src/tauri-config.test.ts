import { describe, expect, it } from "vitest";
import manifest from "../package.json" with { type: "json" };
import cargoToml from "../src-tauri/Cargo.toml?raw";
import capability from "../src-tauri/capabilities/main.json" with { type: "json" };
import tauriConf from "../src-tauri/tauri.conf.json" with { type: "json" };

// Fast feedback for the app's own security settings. DX1's gate checks (scripts/desktop/) are the control.

const EXPECTED_CSP =
  "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; " +
  "connect-src 'self' ipc: http://ipc.localhost http://127.0.0.1:*; object-src 'none'; base-uri 'none'; " +
  "form-action 'none'; frame-src 'none'; frame-ancestors 'none'";

const BANNED = ["fs", "shell", "http", "process", "updater", "log"];

describe("tauri.conf.json", () => {
  it("has the exact CSP", () => {
    expect(tauriConf.app.security.csp).toBe(EXPECTED_CSP);
  });

  it("does not expose the global Tauri object and sets no inline capabilities", () => {
    expect(tauriConf.app.withGlobalTauri).toBe(false);
    expect("capabilities" in tauriConf.app.security).toBe(false);
    expect(JSON.stringify(tauriConf)).not.toContain("dangerousDisableAssetCspModification");
  });
});

describe("the main capability", () => {
  it("is for the main window only", () => {
    expect(capability.windows).toEqual(["main"]);
  });

  it("grants exactly the listed permissions, and never core:default (N8)", () => {
    expect(capability.permissions).toEqual([
      "core:event:allow-listen",
      "core:event:allow-unlisten",
      "core:window:allow-set-focus",
      "core:window:allow-show",
      "core:window:allow-is-focused",
      "core:app:allow-version",
      // The app zoom (app/zoom.ts): only setting the webview's zoom, nothing else of the webview API.
      "core:webview:allow-set-webview-zoom",
      "notification:allow-is-permission-granted",
      "notification:allow-request-permission",
      "notification:allow-notify",
      "allow-fogond-connection",
      "allow-fogond-start",
      "allow-pick-folder",
      { identifier: "opener:allow-open-url", allow: [{ url: "https://*" }] },
    ]);
    expect(JSON.stringify(capability.permissions)).not.toContain("core:default");
  });
});

describe("plugins", () => {
  it("has no banned plugin in Cargo.toml or package.json", () => {
    for (const name of BANNED) {
      expect(cargoToml).not.toContain(`tauri-plugin-${name}`);
      expect(Object.keys(manifest.dependencies)).not.toContain(`@tauri-apps/plugin-${name}`);
    }
  });
});
