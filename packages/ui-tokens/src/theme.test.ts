import { describe, expect, it } from "vitest";
import { applyTheme, initTheme, pickTheme, readStoredTheme, THEME_KEY } from "./theme.ts";

/** A stand-in for `<html>`: the theme code only sets and removes one attribute. */
function fakeRoot() {
  const attributes = new Map<string, string>();
  return {
    setAttribute: (name: string, value: string) => void attributes.set(name, value),
    removeAttribute: (name: string) => void attributes.delete(name),
    getAttribute: (name: string) => attributes.get(name) ?? null,
    hasAttribute: (name: string) => attributes.has(name),
  };
}

function memoryStorage(initial: Record<string, string> = {}) {
  const data = new Map(Object.entries(initial));
  return {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => void data.set(key, value),
  };
}

describe("theme selection", () => {
  it("leaves data-theme off when the human has not picked, so the system decides", () => {
    const root = fakeRoot();
    initTheme(root, memoryStorage());
    expect(root.hasAttribute("data-theme")).toBe(false);
  });

  it("picking sets data-theme and stores fogon.ui.theme; a reload keeps it", () => {
    const root = fakeRoot();
    const storage = memoryStorage();
    pickTheme(root, storage, "light");
    expect(root.getAttribute("data-theme")).toBe("light");
    expect(storage.getItem(THEME_KEY)).toBe("light");
    const reloaded = fakeRoot();
    initTheme(reloaded, storage);
    expect(reloaded.getAttribute("data-theme")).toBe("light");
  });

  it("ignores junk in storage", () => {
    expect(readStoredTheme(memoryStorage({ [THEME_KEY]: "purple" }))).toBeNull();
  });

  it("survives unavailable storage", () => {
    const broken = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("denied");
      },
    };
    const root = fakeRoot();
    expect(readStoredTheme(broken)).toBeNull();
    pickTheme(root, broken, "dark");
    expect(root.getAttribute("data-theme")).toBe("dark");
    applyTheme(root, null);
    expect(root.hasAttribute("data-theme")).toBe(false);
  });
});
