import { useEffect, useState } from "react";
import type { FogondErrorWords } from "../../app/errors.tsx";

/** `value`, but only after it has stopped changing for `ms`; the same object while its JSON is unchanged. */
export function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  const json = JSON.stringify(value);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the JSON stands for the value
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(timer);
  }, [json, ms]);
  return settled;
}

/** What Activity says when a read fails (`app/errors.tsx` has the shared words). */
export const ACTIVITY_ERRORS: FogondErrorWords = {
  what: "Activity",
  setup: "Activity shows up",
};
