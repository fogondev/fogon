/** Route-parameter validators and the one path builder (CISO N3): screens never concatenate `fogond` URLs. */

/** An issue key such as `FOGO-152`. */
const ISSUE_KEY = /^[A-Z][A-Z0-9]{0,9}-[0-9]{1,7}$/;

/** A project or agent name: starts with a letter, no trailing `-`, at most 63 characters (`fogon-core`'s `Name`). */
const NAME = /^[a-z]([a-z0-9-]{0,61}[a-z0-9])?$/;

/** Whether `value` is an issue key. */
export function isIssueKey(value: string | undefined): value is string {
  return value !== undefined && ISSUE_KEY.test(value);
}

/** Whether `value` is a project or agent name. */
export function isName(value: string | undefined): value is string {
  return value !== undefined && NAME.test(value);
}

/** A query value: numbers and strings are sent, `undefined` is left out. */
export type QueryValue = string | number | undefined;

/** Thrown by the path builder for a segment that cannot be part of a path. */
export class InvalidPathError extends Error {
  readonly code = "invalid_path";
  constructor() {
    super("invalid_path");
  }
}

/**
 * Builds `/v1/<segment>/<segment>...[?query]`. Every segment is `encodeURIComponent`ed; an empty segment and the dot
 * segments (`.`, `..`, which a URL parser would resolve) are refused.
 */
export function buildPath(
  segments: readonly string[],
  query: Record<string, QueryValue> = {},
): string {
  const encoded = segments.map((segment) => {
    if (segment === "" || segment === "." || segment === "..") {
      throw new InvalidPathError();
    }
    return encodeURIComponent(segment);
  });
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value !== undefined) {
      params.set(key, String(value));
    }
  }
  const search = params.toString();
  return `/v1/${encoded.join("/")}${search === "" ? "" : `?${search}`}`;
}
