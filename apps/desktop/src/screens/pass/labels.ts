/**
 * The pass's own machine values in words, in the shared status vocabulary: a pull request's CI and review, a gate's
 * verdict and a merge result. Everything else (statuses, stations, GitHub problems) comes from `@fogon/ui`'s labels.
 */
import type { StatusKey } from "@fogon/ui-tokens/status";

/** A label and the state it shows as. */
export interface Labeled {
  label: string;
  status: StatusKey;
}

const unknown = (label: string): Labeled => ({ label, status: "idle" });

const CI: Readonly<Record<string, Labeled>> = {
  passing: { label: "CI passing", status: "done" },
  failing: { label: "CI failing", status: "failed" },
  pending: { label: "CI running", status: "cooking" },
  none: { label: "No CI", status: "idle" },
};

/** A pull request's CI rollup. */
export function ciLabel(ci: string): Labeled {
  return CI[ci] ?? unknown("CI unknown");
}

const REVIEWS: Readonly<Record<string, Labeled>> = {
  approved: { label: "Review approved", status: "done" },
  changes_requested: { label: "Changes requested", status: "blocked" },
  review_required: { label: "Review required", status: "waiting" },
};

/** A pull request's review decision; null when nobody reviewed it. */
export function reviewLabel(decision: string | null): Labeled | null {
  return decision === null ? null : (REVIEWS[decision] ?? unknown("Reviewed"));
}

const STATES: Readonly<Record<string, Labeled>> = {
  merged: { label: "Merged", status: "done" },
  closed: { label: "Closed", status: "idle" },
};

/** A pull request's state, shown only when it is not open (open is what the pass expects). */
export function prStateLabel(state: string): Labeled | null {
  return state === "open" ? null : (STATES[state] ?? unknown("Not open"));
}

const VERDICTS: Readonly<Record<string, Labeled>> = {
  approved: { label: "Approved", status: "done" },
  rejected: { label: "Rejected", status: "failed" },
  unknown: { label: "Unclear", status: "waiting" },
};

/** A gate's newest verdict. `unknown` is a result Fogón cannot read, or a thread that may miss a newer one. */
export function verdictLabel(verdict: string): Labeled {
  return VERDICTS[verdict] ?? VERDICTS.unknown ?? unknown("Unclear");
}

const MERGES: Readonly<Record<string, Labeled>> = {
  merged: { label: "Merged", status: "done" },
  already_merged: { label: "Already merged", status: "done" },
  failed: { label: "Not merged", status: "failed" },
  not_tried: { label: "Not tried", status: "idle" },
};

/** What happened to one pull request of a merge. */
export function mergeLabel(result: string): Labeled {
  return MERGES[result] ?? unknown("Unknown");
}

/** `2 pull requests`, `1 pull request`. */
export function pullRequests(count: number): string {
  return `${count} pull request${count === 1 ? "" : "s"}`;
}
