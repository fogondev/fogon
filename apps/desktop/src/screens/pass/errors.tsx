import { Notice } from "@fogon/ui";
import { codeOf, type FogondErrorWords } from "../../app/errors.tsx";

/** What the pass says when its read fails (`app/errors.tsx` has the shared words). */
export const PASS_ERRORS: FogondErrorWords = {
  what: "The pass",
  setup: "The pass opens",
  failed: "The pass failed to load",
  codes: {
    not_found: {
      title: "Fogón does not know this issue",
      body: "Check the issue key, or the issue belongs to a project outside the kitchen.",
    },
  },
};

/** What went wrong with a decision. `409 conflict` and a missing route get their own words. */
export function ActionError({ error, what }: { error: unknown; what: string }) {
  switch (codeOf(error)) {
    case "conflict":
      return (
        <Notice tone="warning" title="This changed since you looked">
          The pass was refreshed. Check it and decide again.
        </Notice>
      );
    case "orchestrator_unavailable":
      return (
        <Notice title="The orchestrator did not answer">
          {what} did not go through; try again.
        </Notice>
      );
    default:
      return (
        <Notice title={`${what} failed`}>
          The daemon answered with {codeOf(error)}. Nothing was changed.
        </Notice>
      );
  }
}
