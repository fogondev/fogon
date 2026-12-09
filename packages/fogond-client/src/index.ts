// The fogond client (FOGO-151 part A4): the contract types, the fetch wrapper that holds the token in memory only,
// and the path builder with the route-parameter validators.

export {
  type ClientOptions,
  type ClientState,
  CONTRACT_MAJOR,
  CONTRACT_MIN_MINOR,
  type ConnectionProvider,
  type ConnectionResult,
  createClient,
  type FogondClient,
  FogondError,
  isSupportedContract,
  type PostOptions,
} from "./client.ts";
export {
  BACKOFF_MS,
  type FogondEvent,
  type KnownEventType,
  type StreamStatus,
  startEventStream,
  TOO_MANY_STREAMS_MS,
} from "./events.ts";
export type { components, paths as FogondPaths } from "./generated/fogond.ts";
export { type Filters, keys, type QueryKey } from "./keys.ts";
export { buildPath, InvalidPathError, isIssueKey, isName, type QueryValue } from "./paths.ts";
export { type CacheEffect, cacheEffects, MAX_ACTION_LINES, SHAPE_MISMATCH } from "./rules.ts";
export { createSseParser, MAX_EVENT_BYTES, type SseEvent, SseTooLargeError } from "./sse.ts";
