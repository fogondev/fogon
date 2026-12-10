import type { ConnectionProvider, ConnectionResult } from "@fogon/fogond-client";

/** What Playwright's `addInitScript` sets for the E2E suite. */
declare global {
  interface Window {
    __FOGON_E2E_CONNECTION__?: () => ConnectionResult | Promise<ConnectionResult>;
  }
}

/**
 * The connection provider of the E2E suite (a browser has no Tauri command). Only `e2e` builds import this file.
 * The page script reads `~/.fogon/fogond.json` of the temporary HOME on the Playwright side.
 */
export const e2eProvider: ConnectionProvider = async () =>
  (await window.__FOGON_E2E_CONNECTION__?.()) ?? { status: "not_running", reason: "missing_file" };

declare global {
  interface Window {
    __FOGON_E2E_PICK_FOLDER__?: () => string | null | Promise<string | null>;
  }
}

/** The folder the E2E page picks (a browser has no system picker): what the spec's page script answers. */
export const e2ePickFolder = async (): Promise<string | null> =>
  (await window.__FOGON_E2E_PICK_FOLDER__?.()) ?? null;
