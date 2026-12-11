import { afterEach, describe, expect, it, vi } from "vitest";
import {
  applyWebviewZoom,
  clampZoom,
  createZoomStore,
  DEFAULT_ZOOM,
  handleZoomKey,
  nextZoom,
  readZoom,
  ZOOM_KEY,
  ZOOM_STEPS,
  zoomPercent,
  zoomShortcut,
  zoomShortcutKeys,
} from "./zoom.ts";

// The app zoom: ⌘= / ⌘+ in, ⌘- out, ⌘0 back to 100 % (Ctrl elsewhere), 80–150 % in 10 % steps, kept in
// localStorage under `fogon.ui.zoom` and applied to the webview at startup.

/** A storage that keeps its items in a map, and can refuse to read or write like a private window does. */
function memoryStorage(initial: Record<string, string> = {}, broken = false) {
  const items = new Map(Object.entries(initial));
  return {
    items,
    getItem: (key: string) => {
      if (broken) throw new Error("no storage");
      return items.get(key) ?? null;
    },
    setItem: (key: string, value: string) => {
      if (broken) throw new Error("no storage");
      items.set(key, value);
    },
  };
}

function key(init: KeyboardEventInit): KeyboardEvent {
  return new KeyboardEvent("keydown", { cancelable: true, ...init });
}

describe("the zoom steps", () => {
  it("go from 80 % to 150 % in 10 % steps, 100 % being the default", () => {
    expect(ZOOM_STEPS).toEqual([0.8, 0.9, 1, 1.1, 1.2, 1.3, 1.4, 1.5]);
    expect(DEFAULT_ZOOM).toBe(1);
  });

  it("clamp a value to the nearest step, and anything unusable to 100 %", () => {
    expect(clampZoom(0.5)).toBe(0.8);
    expect(clampZoom(3)).toBe(1.5);
    expect(clampZoom(1.12)).toBe(1.1);
    expect(clampZoom(1.16)).toBe(1.2);
    expect(clampZoom(Number.NaN)).toBe(1);
    expect(clampZoom(Number.POSITIVE_INFINITY)).toBe(1);
  });

  it("move one step in and out, stop at the ends, and reset to 100 %", () => {
    expect(nextZoom(1, "in")).toBe(1.1);
    expect(nextZoom(1, "out")).toBe(0.9);
    expect(nextZoom(1.5, "in")).toBe(1.5);
    expect(nextZoom(0.8, "out")).toBe(0.8);
    expect(nextZoom(1.3, "reset")).toBe(1);
    // A value between steps moves from its nearest step.
    expect(nextZoom(1.12, "in")).toBe(1.2);
  });

  it("read as a percentage", () => {
    expect(zoomPercent(1)).toBe("100%");
    expect(zoomPercent(1.1)).toBe("110%");
    expect(zoomPercent(0.8)).toBe("80%");
  });
});

describe("the stored zoom", () => {
  it("is read from fogon.ui.zoom and clamped", () => {
    expect(ZOOM_KEY).toBe("fogon.ui.zoom");
    expect(readZoom(memoryStorage({ "fogon.ui.zoom": "1.2" }))).toBe(1.2);
    expect(readZoom(memoryStorage({ "fogon.ui.zoom": "9" }))).toBe(1.5);
  });

  it("is 100 % when nothing usable is stored or the storage refuses", () => {
    expect(readZoom(memoryStorage())).toBe(1);
    expect(readZoom(memoryStorage({ "fogon.ui.zoom": "big" }))).toBe(1);
    expect(readZoom(memoryStorage({ "fogon.ui.zoom": "" }))).toBe(1);
    expect(readZoom(memoryStorage({}, true))).toBe(1);
    expect(readZoom(null)).toBe(1);
  });
});

describe("the zoom store", () => {
  it("applies the stored zoom at startup", () => {
    const apply = vi.fn(async () => true);
    const store = createZoomStore({ storage: memoryStorage({ "fogon.ui.zoom": "1.3" }), apply });
    expect(store.get()).toBe(1.3);
    store.start();
    expect(apply).toHaveBeenCalledWith(1.3);
  });

  it("steps, persists, applies and tells its listeners", () => {
    const storage = memoryStorage();
    const apply = vi.fn(async () => true);
    const store = createZoomStore({ storage, apply });
    const listener = vi.fn();
    const unsubscribe = store.subscribe(listener);
    store.step("in");
    expect(store.get()).toBe(1.1);
    expect(storage.items.get("fogon.ui.zoom")).toBe("1.1");
    expect(apply).toHaveBeenLastCalledWith(1.1);
    expect(listener).toHaveBeenCalledTimes(1);
    store.step("reset");
    expect(storage.items.get("fogon.ui.zoom")).toBe("1");
    unsubscribe();
    store.step("out");
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it("does nothing at an end: no write, no apply, no notice", () => {
    const storage = memoryStorage({ "fogon.ui.zoom": "1.5" });
    const apply = vi.fn(async () => true);
    const store = createZoomStore({ storage, apply });
    const listener = vi.fn();
    store.subscribe(listener);
    store.step("in");
    expect(apply).not.toHaveBeenCalled();
    expect(listener).not.toHaveBeenCalled();
  });

  it("keeps the zoom for the session when the storage refuses a write", () => {
    const store = createZoomStore({ storage: memoryStorage({}, true), apply: async () => true });
    expect(() => store.step("in")).not.toThrow();
    expect(store.get()).toBe(1.1);
  });
});

describe("the zoom shortcuts", () => {
  it("are ⌘= and ⌘+ in, ⌘- out and ⌘0 back, with Ctrl too", () => {
    expect(zoomShortcut(key({ key: "=", code: "Equal", metaKey: true }))).toBe("in");
    expect(zoomShortcut(key({ key: "+", code: "Equal", metaKey: true, shiftKey: true }))).toBe(
      "in",
    );
    expect(zoomShortcut(key({ key: "-", code: "Minus", ctrlKey: true }))).toBe("out");
    expect(zoomShortcut(key({ key: "0", code: "Digit0", ctrlKey: true }))).toBe("reset");
    expect(zoomShortcut(key({ key: "+", code: "NumpadAdd", metaKey: true }))).toBe("in");
    expect(zoomShortcut(key({ key: "-", code: "NumpadSubtract", metaKey: true }))).toBe("out");
    expect(zoomShortcut(key({ key: "0", code: "Numpad0", metaKey: true }))).toBe("reset");
  });

  it("follow the character typed, so they work on any keyboard layout", () => {
    // A German layout: "+" has its own key (code BracketRight) and the key at `Minus` types "ß".
    expect(zoomShortcut(key({ key: "+", code: "BracketRight", metaKey: true }))).toBe("in");
    expect(zoomShortcut(key({ key: "-", code: "Slash", metaKey: true }))).toBe("out");
    expect(zoomShortcut(key({ key: "ß", code: "Minus", metaKey: true }))).toBeNull();
  });

  it("ignore the keys without ⌘ or Ctrl, with Alt, while composing, and other keys", () => {
    expect(zoomShortcut(key({ key: "=", code: "Equal" }))).toBeNull();
    expect(zoomShortcut(key({ key: "=", code: "Equal", metaKey: true, altKey: true }))).toBeNull();
    expect(
      zoomShortcut(key({ key: "=", code: "Equal", metaKey: true, isComposing: true })),
    ).toBeNull();
    expect(zoomShortcut(key({ key: "\\", code: "Backslash", metaKey: true }))).toBeNull();
    expect(zoomShortcut(key({ key: "1", code: "Digit1", metaKey: true }))).toBeNull();
  });

  it("are written the platform's way", () => {
    expect(zoomShortcutKeys("in", true)).toEqual(["⌘", "+"]);
    expect(zoomShortcutKeys("out", true)).toEqual(["⌘", "−"]);
    expect(zoomShortcutKeys("reset", false)).toEqual(["Ctrl", "0"]);
  });
});

describe("the zoom key handler", () => {
  it("zooms the webview and keeps the key from the page", () => {
    const store = createZoomStore({ storage: memoryStorage(), apply: async () => true });
    const event = key({ key: "=", code: "Equal", metaKey: true });
    expect(handleZoomKey(event, store, true)).toBe(true);
    expect(event.defaultPrevented).toBe(true);
    expect(store.get()).toBe(1.1);
  });

  it("leaves the keys to the browser outside the app's webview, and other keys alone", () => {
    const store = createZoomStore({ storage: memoryStorage(), apply: async () => true });
    const zoomKey = key({ key: "=", code: "Equal", metaKey: true });
    expect(handleZoomKey(zoomKey, store, false)).toBe(false);
    expect(zoomKey.defaultPrevented).toBe(false);
    const other = key({ key: "k", code: "KeyK", metaKey: true });
    expect(handleZoomKey(other, store, true)).toBe(false);
    expect(other.defaultPrevented).toBe(false);
    expect(store.get()).toBe(1);
  });
});

describe("applying the zoom", () => {
  afterEach(() => {
    vi.doUnmock("@tauri-apps/api/webview");
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  });

  it("is a no-op outside Tauri, without throwing", async () => {
    await expect(applyWebviewZoom(1.2)).resolves.toBe(false);
  });

  it("sets the webview's zoom inside Tauri", async () => {
    const setZoom = vi.fn(async () => {});
    vi.doMock("@tauri-apps/api/webview", () => ({ getCurrentWebview: () => ({ setZoom }) }));
    Object.assign(window, { __TAURI_INTERNALS__: {} });
    await expect(applyWebviewZoom(1.2)).resolves.toBe(true);
    expect(setZoom).toHaveBeenCalledWith(1.2);
  });

  it("reports a refused zoom instead of throwing (a missing permission)", async () => {
    vi.doMock("@tauri-apps/api/webview", () => ({
      getCurrentWebview: () => ({ setZoom: async () => Promise.reject(new Error("not allowed")) }),
    }));
    Object.assign(window, { __TAURI_INTERNALS__: {} });
    await expect(applyWebviewZoom(1.2)).resolves.toBe(false);
  });
});
