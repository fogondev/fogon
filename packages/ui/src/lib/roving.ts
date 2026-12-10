import { type KeyboardEvent, type RefObject, useLayoutEffect } from "react";

/** Finds the focusable items of a roving group and which of them is disabled. */
export interface RovingItems {
  /** Every item, in document order. */
  items: (root: HTMLElement) => HTMLElement[];
  /** The item to make the tab stop when focus is outside the group (the selected one). */
  current: (root: HTMLElement) => HTMLElement | null;
}

function enabled(items: HTMLElement[]): HTMLElement[] {
  return items.filter((item) => item.getAttribute("aria-disabled") !== "true");
}

/** Makes `next` the group's one tab stop. */
function setStop(items: HTMLElement[], next: HTMLElement | undefined) {
  for (const item of items) {
    item.tabIndex = item === next ? 0 : -1;
  }
}

/**
 * Roving focus: the group is one tab stop (the focused item, else the current one, else the first), and the
 * arrow keys, Home and End move between its enabled items. Tabindex is kept on the DOM, so links drawn by the
 * app's router need no extra props.
 */
export function useRovingFocus(root: RefObject<HTMLElement | null>, find: RovingItems) {
  useLayoutEffect(() => {
    const element = root.current;
    if (element === null) {
      return;
    }
    const items = find.items(element);
    const usable = enabled(items);
    const focused = usable.find((item) => item.contains(document.activeElement));
    const current = find.current(element);
    const stop =
      focused ?? (current !== null && usable.includes(current) ? current : undefined) ?? usable[0];
    setStop(items, stop);
  });

  return {
    onFocus(event: { target: EventTarget }) {
      const element = root.current;
      if (element === null) {
        return;
      }
      const items = find.items(element);
      const target = items.find((item) => item === event.target);
      if (target !== undefined) {
        setStop(items, target);
      }
    },
    onKeyDown(event: KeyboardEvent<HTMLElement>) {
      const element = root.current;
      if (element === null) {
        return;
      }
      const usable = enabled(find.items(element));
      const index = usable.indexOf(event.target as HTMLElement);
      if (index === -1) {
        return;
      }
      const last = usable.length - 1;
      const next =
        event.key === "ArrowDown"
          ? Math.min(index + 1, last)
          : event.key === "ArrowUp"
            ? Math.max(index - 1, 0)
            : event.key === "Home"
              ? 0
              : event.key === "End"
                ? last
                : null;
      if (next === null) {
        return;
      }
      event.preventDefault();
      usable[next]?.focus();
    },
  };
}
