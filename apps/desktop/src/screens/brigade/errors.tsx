import { InlineCode } from "@fogon/ui";
import type { FogondErrorWords } from "../../app/errors.tsx";

/** What the brigade says when a read fails, in the words of its routes (`app/errors.tsx` has the shared ones). */
export const BRIGADE_ERRORS: FogondErrorWords = {
  what: "The brigade",
  setup: "The brigade shows up",
  codes: {
    not_found: {
      title: "The brigade has no such station",
      body: "Check the agent name, or go back to the brigade.",
    },
    refused: {
      tone: "warning",
      title: "This station cannot be shown",
      body: (
        <InlineCode text="A role with two or more agents makes every station detail unavailable. Keep one agent per role in `factory.yaml`." />
      ),
    },
  },
};
