import { open } from "@tauri-apps/plugin-dialog";

/**
 * Asks the human for a folder with the system's own directory picker (D47: the one thing the webview asks Tauri
 * for besides the connection). Null when the picker is cancelled. In `e2e` builds, which run in a plain browser, the
 * test page answers instead.
 */
export async function pickFolder(): Promise<string | null> {
  if (import.meta.env.MODE === "e2e" && !("__TAURI_INTERNALS__" in window)) {
    return (await import("./e2e-provider.ts")).e2ePickFolder();
  }
  const selected = await open({ directory: true, multiple: false });
  return typeof selected === "string" ? selected : null;
}
