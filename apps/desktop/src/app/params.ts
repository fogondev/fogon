/** Route parameters are validated before anything uses them; an invalid one renders not-found. */

/** The project the chat opens on until the project list comes from `fogond` (connection part). */
export const DEFAULT_PROJECT = "fogon";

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
