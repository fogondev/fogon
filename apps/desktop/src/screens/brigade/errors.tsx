import type { FogondErrorWords } from "../../app/errors.tsx";

/**
 * What the brigade says when a read fails, in the words of its routes (`app/errors.tsx` has the shared ones). A
 * refused profile (two agents share a role) is not an error here: the profile says it calmly in its body.
 */
export const BRIGADE_ERRORS: FogondErrorWords = {
  what: "The brigade",
  setup: "The brigade shows up",
  codes: {
    not_found: {
      title: "The brigade has no such station",
      body: "Check the agent name, or go back to the brigade.",
    },
  },
};
