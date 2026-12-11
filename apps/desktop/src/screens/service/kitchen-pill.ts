import type { components } from "@fogon/fogond-client";
import type { StatusKey } from "@fogon/ui-tokens/status";
import { useSyncExternalStore } from "react";

type KitchenState = components["schemas"]["KitchenState"];

/** The kitchen's live state for a page's `StatusPill`: its state in the vocabulary and the words. */
export interface KitchenPill {
  status: StatusKey;
  text: string;
}

/**
 * What the pill beside a page's title says, from `GET /v1/kitchen/state` only: "Kitchen is hot · 2 burners on"
 * while stations cook, "Kitchen is quiet" when none does, "Kitchen closed" while fogond is not running or not set
 * up. `null` while the state is loading: no pill rather than a guess.
 */
export function kitchenPill(kitchen: KitchenState | undefined, open: boolean): KitchenPill | null {
  if (!open) {
    return { status: "idle", text: "Kitchen closed" };
  }
  if (kitchen === undefined) {
    return null;
  }
  const on = kitchen.agents_active;
  if (on > 0) {
    return {
      status: "cooking",
      text: `Kitchen is hot · ${on} ${on === 1 ? "burner" : "burners"} on`,
    };
  }
  return { status: "idle", text: "Kitchen is quiet" };
}

function subscribe(query: string) {
  return (onChange: () => void) => {
    if (typeof window.matchMedia !== "function") {
      return () => {};
    }
    const list = window.matchMedia(query);
    list.addEventListener?.("change", onChange);
    return () => list.removeEventListener?.("change", onChange);
  };
}

/** Whether the window is at most `px` CSS pixels wide (a `max-width` media query), following changes. */
export function useWindowAtMost(px: number): boolean {
  const query = `(max-width: ${px - 0.02}px)`;
  return useSyncExternalStore(
    subscribe(query),
    () => typeof window.matchMedia === "function" && window.matchMedia(query).matches,
    () => false,
  );
}

/** Whether the window is at least `px` CSS pixels wide (a `min-width` media query); false without `matchMedia`. */
export function useWindowAtLeast(px: number): boolean {
  const query = `(min-width: ${px}px)`;
  return useSyncExternalStore(
    subscribe(query),
    () => typeof window.matchMedia === "function" && window.matchMedia(query).matches,
    () => false,
  );
}
