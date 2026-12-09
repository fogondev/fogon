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
export type { components, paths as FogondPaths } from "./generated/fogond.ts";
export { buildPath, InvalidPathError, isIssueKey, isName, type QueryValue } from "./paths.ts";
