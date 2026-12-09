/** Route parameters are validated before anything uses them; an invalid one renders not-found. */
export { isIssueKey, isName } from "@fogon/fogond-client";

/** The project the chat opens on until the project list comes from `fogond` (connection part). */
export const DEFAULT_PROJECT = "fogon";
