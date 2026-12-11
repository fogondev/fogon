import { type AnimationEvent, useEffect, useRef, useState } from "react";

/**
 * Marks a row for a short ember fill when `changeKey` changes between renders (its state, its status), and never
 * when the row first appears: "what just changed?" at a glance on a live board. The fill is `.fogon-row-changed` in
 * `ui.css`; the returned props go on the row's element.
 */
export function useChangeFlash(changeKey: string | undefined): {
  className: string | undefined;
  "data-changed"?: string;
  "data-changed-again"?: "";
  onAnimationEnd: (event: AnimationEvent<HTMLElement>) => void;
} {
  const previous = useRef(changeKey);
  const [count, setCount] = useState(0);

  useEffect(() => {
    if (
      changeKey !== undefined &&
      previous.current !== undefined &&
      changeKey !== previous.current
    ) {
      setCount((n) => n + 1);
    }
    previous.current = changeKey;
  }, [changeKey]);

  const onAnimationEnd = (event: AnimationEvent<HTMLElement>) => {
    // Only the row's own fill: a status dot's pulse inside it bubbles up too.
    if (event.target === event.currentTarget) {
      setCount(0);
    }
  };

  if (count === 0) {
    return { className: undefined, onAnimationEnd };
  }
  return {
    className: "fogon-row-changed",
    "data-changed": String(count),
    ...(count % 2 === 0 ? { "data-changed-again": "" as const } : {}),
    onAnimationEnd,
  };
}
