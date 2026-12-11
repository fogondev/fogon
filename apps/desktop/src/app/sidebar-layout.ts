import {
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";

// The sidebar's layout state (design/critique/round-1.md, "Adaptive plan"). The numbers mirror the layout tokens of
// design/tokens.json (`sidebar-width`, `sidebar-rail`, `breakpoint.rail`): the CSS reads the tokens, this file needs
// the same values to clamp a drag and to answer `aria-valuenow`.

/** The default width of the expanded sidebar, and the range the user can drag it in. */
export const SIDEBAR_WIDTH = { default: 240, min: 200, max: 320 } as const;
/** One arrow key on the resize handle moves the edge this much. */
export const SIDEBAR_STEP = 8;
/** Below this window width the sidebar is an icon rail (`--breakpoint-rail`). */
const RAIL_QUERY = "(max-width: 1099.98px)";

const COLLAPSED_KEY = "fogon.ui.sidebar.collapsed";
const WIDTH_KEY = "fogon.ui.sidebar.width";

/**
 * How the sidebar is drawn: `expanded` beside the content, `rail` as icons only, `overlay` expanded over the content
 * (a rail the user opened on a narrow window).
 */
export type SidebarMode = "expanded" | "rail" | "overlay";

export function clampWidth(width: number): number {
  return Math.min(SIDEBAR_WIDTH.max, Math.max(SIDEBAR_WIDTH.min, Math.round(width)));
}

// Storage can be missing or refuse a write (private mode, a full quota): the sidebar then just does not remember.
function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Nothing to do: the choice holds for this session only.
  }
}

function storedWidth(): number {
  const raw = read(WIDTH_KEY);
  const value = raw === null ? Number.NaN : Number(raw);
  return Number.isFinite(value) ? clampWidth(value) : SIDEBAR_WIDTH.default;
}

function subscribeTo(query: string) {
  return (onChange: () => void) => {
    if (typeof window.matchMedia !== "function") {
      return () => {};
    }
    const list = window.matchMedia(query);
    list.addEventListener("change", onChange);
    return () => list.removeEventListener("change", onChange);
  };
}

const subscribeRail = subscribeTo(RAIL_QUERY);
const railSnapshot = () =>
  typeof window.matchMedia === "function" && window.matchMedia(RAIL_QUERY).matches;

/** True while the window is narrower than the rail breakpoint. */
export function useNarrowWindow(): boolean {
  return useSyncExternalStore(subscribeRail, railSnapshot, () => false);
}

/** The sidebar's mode, width and the actions on them; the shell owns one and hands it to the sidebar. */
export interface SidebarLayout {
  mode: SidebarMode;
  /** The expanded width in px (also the overlay's). */
  width: number;
  /** Collapse or expand: on a wide window the choice persists; on a narrow one it opens or closes the overlay. */
  toggle: () => void;
  /** Close the overlay, if it is open; `refocus` moves the focus to the toggle (after Esc). */
  closeOverlay: (refocus?: boolean) => void;
  /** Set the width while dragging; `commit` stores it. */
  resize: (width: number, commit: boolean) => void;
  /** The toggle's element, so the focus can follow the toggle when its mode changes. */
  toggleRef: RefObject<HTMLButtonElement | null>;
}

export function useSidebarLayout(): SidebarLayout {
  const narrow = useNarrowWindow();
  const [collapsed, setCollapsed] = useState(() => read(COLLAPSED_KEY) === "true");
  const [overlay, setOverlay] = useState(false);
  const [width, setWidth] = useState(storedWidth);
  const toggleRef = useRef<HTMLButtonElement | null>(null);
  // Set when the toggle (or Esc) changes the mode, so the focus lands on the toggle drawn for the new mode.
  const refocus = useRef(false);

  // The overlay belongs to the narrow window: crossing the breakpoint closes it.
  useEffect(() => {
    if (!narrow) {
      setOverlay(false);
    }
  }, [narrow]);

  const mode: SidebarMode = narrow
    ? overlay
      ? "overlay"
      : "rail"
    : collapsed
      ? "rail"
      : "expanded";

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when the mode changes, after the new toggle mounted
  useEffect(() => {
    if (refocus.current) {
      refocus.current = false;
      toggleRef.current?.focus();
    }
  }, [mode]);

  const toggle = useCallback(() => {
    refocus.current = toggleRef.current !== null && document.activeElement === toggleRef.current;
    if (narrow) {
      setOverlay((open) => !open);
      return;
    }
    setCollapsed((was) => {
      write(COLLAPSED_KEY, String(!was));
      return !was;
    });
  }, [narrow]);

  const closeOverlay = useCallback((focusToggle = false) => {
    refocus.current = focusToggle;
    setOverlay(false);
  }, []);

  const resize = useCallback((next: number, commit: boolean) => {
    const value = clampWidth(next);
    setWidth(value);
    if (commit) {
      write(WIDTH_KEY, String(value));
    }
  }, []);

  return { mode, width, toggle, closeOverlay, resize, toggleRef };
}

/** Whether `event` is the sidebar shortcut: ⌘\ on macOS, Ctrl+\ elsewhere (either is accepted everywhere). */
export function isSidebarShortcut(event: KeyboardEvent): boolean {
  if (!(event.metaKey || event.ctrlKey) || event.isComposing) {
    return false;
  }
  return event.key === "\\" || event.code === "Backslash";
}

/** Whether shortcuts are written with ⌘ (macOS) rather than Ctrl. */
export function isMacPlatform(): boolean {
  return typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.userAgent);
}

/** The shortcut as the platform writes it, for tooltips. */
export function sidebarShortcutLabel(): string {
  return isMacPlatform() ? "⌘\\" : "Ctrl+\\";
}
