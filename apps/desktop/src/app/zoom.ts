import { useSyncExternalStore } from "react";

/**
 * The app zoom (design/ui-design.md, "Visual system", Zoom): the whole window larger or smaller, for a big
 * low-density screen or tired eyes. ⌘= / ⌘+ zoom in, ⌘- zoom out, ⌘0 goes back to 100 % (Ctrl elsewhere); the
 * sidebar footer has the same three in a menu. The level is kept in localStorage and applied at startup.
 *
 * It is the webview's own zoom (Tauri's `setZoom`), so the window's width in CSS pixels changes with it and the
 * breakpoints (the rail below 1100 px, the page gutter) follow. Outside Tauri (the browser in development, the E2E
 * suite) nothing is applied and the keys are left to the browser, whose own zoom does the same: a CSS `zoom` on the
 * root would not move the breakpoints and would push the full-height shell past the window.
 */

/** The localStorage key of the zoom level. */
export const ZOOM_KEY = "fogon.ui.zoom";

/** The levels, smallest first: 80 % to 150 % in 10 % steps. */
export const ZOOM_STEPS: readonly number[] = [0.8, 0.9, 1, 1.1, 1.2, 1.3, 1.4, 1.5];

export const DEFAULT_ZOOM = 1;

/** What a key or a menu item asks for. */
export type ZoomAction = "in" | "out" | "reset";

const MIN_ZOOM = ZOOM_STEPS[0] ?? DEFAULT_ZOOM;
const MAX_ZOOM = ZOOM_STEPS.at(-1) ?? DEFAULT_ZOOM;

/** The step nearest to `value`; 100 % for a value that is not a number. */
export function clampZoom(value: number): number {
  if (!Number.isFinite(value)) {
    return DEFAULT_ZOOM;
  }
  let nearest = DEFAULT_ZOOM;
  for (const step of ZOOM_STEPS) {
    if (Math.abs(step - value) < Math.abs(nearest - value)) {
      nearest = step;
    }
  }
  return nearest;
}

/** The level after `action`: one step in or out (staying at the ends), or back to 100 %. */
export function nextZoom(current: number, action: ZoomAction): number {
  if (action === "reset") {
    return DEFAULT_ZOOM;
  }
  const at = ZOOM_STEPS.indexOf(clampZoom(current));
  const next = action === "in" ? Math.min(at + 1, ZOOM_STEPS.length - 1) : Math.max(at - 1, 0);
  return ZOOM_STEPS[next] ?? DEFAULT_ZOOM;
}

/** Whether a level can still go `in` or `out`. */
export function canZoom(current: number, action: "in" | "out"): boolean {
  return action === "in" ? current < MAX_ZOOM : current > MIN_ZOOM;
}

/** "110%". */
export function zoomPercent(zoom: number): string {
  return `${Math.round(zoom * 100)}%`;
}

/** The part of a storage the zoom uses; it may throw (a private window, a full quota). */
type ZoomStorage = Pick<Storage, "getItem" | "setItem">;

/** The stored level, clamped; 100 % when nothing usable is stored or the storage refuses. */
export function readZoom(storage: ZoomStorage | null): number {
  try {
    const raw = storage?.getItem(ZOOM_KEY) ?? null;
    return raw === null || raw.trim() === "" ? DEFAULT_ZOOM : clampZoom(Number(raw));
  } catch {
    return DEFAULT_ZOOM;
  }
}

function writeZoom(storage: ZoomStorage | null, zoom: number): void {
  try {
    storage?.setItem(ZOOM_KEY, String(zoom));
  } catch {
    // Nothing to do: the level holds for this session only.
  }
}

/** The zoom level the keys and the menu share. */
export interface ZoomStore {
  get(): number;
  /** Applies the stored level (once, at startup). */
  start(): void;
  /** Moves the level; at an end it does nothing. */
  step(action: ZoomAction): void;
  subscribe(listener: () => void): () => void;
}

/** A store over `storage` that hands each new level to `apply`. */
export function createZoomStore({
  storage,
  apply,
}: {
  storage: ZoomStorage | null;
  apply: (zoom: number) => Promise<boolean>;
}): ZoomStore {
  let zoom = readZoom(storage);
  const listeners = new Set<() => void>();
  return {
    get: () => zoom,
    start: () => {
      void apply(zoom);
    },
    step: (action) => {
      const next = nextZoom(zoom, action);
      if (next === zoom) {
        return;
      }
      zoom = next;
      writeZoom(storage, zoom);
      void apply(zoom);
      for (const listener of listeners) {
        listener();
      }
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

/** Whether the page runs in the app's webview, where the zoom can be set. */
export function webviewZoomAvailable(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * Sets the webview's zoom (the `core:webview:allow-set-webview-zoom` permission). False outside Tauri and when
 * Tauri refuses; it never throws.
 */
export async function applyWebviewZoom(zoom: number): Promise<boolean> {
  if (!webviewZoomAvailable()) {
    return false;
  }
  try {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    await getCurrentWebview().setZoom(zoom);
    return true;
  } catch {
    return false;
  }
}

/** Which zoom a key press asks for: ⌘ or Ctrl with `=` or `+`, `-`, `0` (the main row or the keypad). */
export function zoomShortcut(event: KeyboardEvent): ZoomAction | null {
  if (!(event.metaKey || event.ctrlKey) || event.altKey || event.isComposing) {
    return null;
  }
  // The character typed, not the key's place: on some layouts `+` has a key of its own and `-` sits elsewhere.
  switch (event.key) {
    case "=":
    case "+":
      return "in";
    case "-":
      return "out";
    case "0":
      return "reset";
    default:
      return null;
  }
}

/**
 * Answers a zoom key: in the app's webview (`intercept`) it moves the level and keeps the key from the page.
 * Elsewhere the browser's own zoom answers it. True when it handled the key.
 */
export function handleZoomKey(event: KeyboardEvent, store: ZoomStore, intercept: boolean): boolean {
  if (!intercept) {
    return false;
  }
  const action = zoomShortcut(event);
  if (action === null) {
    return false;
  }
  event.preventDefault();
  store.step(action);
  return true;
}

/** A shortcut as the platform writes it, for the menu. */
export function zoomShortcutKeys(action: ZoomAction, mac: boolean): readonly string[] {
  const key = action === "in" ? "+" : action === "out" ? "−" : "0";
  return [mac ? "⌘" : "Ctrl", key];
}

function localStorageOrNull(): ZoomStorage | null {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
}

let shared: ZoomStore | null = null;

/** The app's one zoom store, over localStorage and the webview. */
export function appZoom(): ZoomStore {
  shared ??= createZoomStore({ storage: localStorageOrNull(), apply: applyWebviewZoom });
  return shared;
}

/** Applies the stored level and answers the zoom keys on every screen; returns the cleanup. */
export function installAppZoom(target: Window = window): () => void {
  const store = appZoom();
  store.start();
  const onKey = (event: KeyboardEvent) => {
    handleZoomKey(event, store, webviewZoomAvailable());
  };
  target.addEventListener("keydown", onKey);
  return () => target.removeEventListener("keydown", onKey);
}

/** The current level and the way to move it, for the zoom menu. */
export function useZoom(store: ZoomStore = appZoom()): {
  zoom: number;
  step: (action: ZoomAction) => void;
} {
  const zoom = useSyncExternalStore(store.subscribe, store.get);
  return { zoom, step: store.step };
}
