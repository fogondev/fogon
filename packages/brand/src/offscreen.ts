import { type RefObject, useEffect } from "react";

/*
 * Loops that nobody sees still cost paint. One IntersectionObserver for every character marks the ones off screen
 * with `data-offscreen`, and brand.css pauses their animations. The attribute is set on the element directly, so
 * scrolling never re-renders React and no JavaScript runs per frame.
 */
let shared: IntersectionObserver | null = null;

function observer(): IntersectionObserver | null {
  if (shared === null && typeof IntersectionObserver === "function") {
    shared = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          entry.target.toggleAttribute("data-offscreen", !entry.isIntersecting);
        }
      },
      { rootMargin: "64px" },
    );
  }
  return shared;
}

/** Pauses the element's animations while it is off screen; does nothing when it does not move. */
export function useOffscreenPause(ref: RefObject<Element | null>, moving: boolean): void {
  useEffect(() => {
    const element = ref.current;
    const watcher = moving ? observer() : null;
    if (element === null || watcher === null) {
      return;
    }
    watcher.observe(element);
    return () => {
      watcher.unobserve(element);
      element.removeAttribute("data-offscreen");
    };
  }, [ref, moving]);
}
