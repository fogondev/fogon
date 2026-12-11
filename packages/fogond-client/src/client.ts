import type { components } from "./generated/fogond.ts";
import { buildPath } from "./paths.ts";

/** What `fogond_connection` answers (the Tauri command, or the `e2e` provider). */
export type ConnectionResult =
  | { status: "ok"; url: string; token: string; pid: number; started_at: string }
  | { status: "not_running"; reason: string };

/** Asks the shell for the daemon's URL and token. */
export type ConnectionProvider = () => Promise<ConnectionResult>;

/** The client's view of the daemon. Never carries the token. */
export type ClientState =
  | { kind: "connecting" }
  | { kind: "not_running"; reason: string }
  | { kind: "incompatible"; contractVersion: string }
  | { kind: "connected"; setupMode: boolean };

/** The oldest contract the app speaks: `2.MIN_MINOR`. A lower minor, or another major, is incompatible. */
export const CONTRACT_MAJOR = 2;
/** See `CONTRACT_MAJOR`. */
export const CONTRACT_MIN_MINOR = 0;

/**
 * An error of a request. Its enumerable fields are the error `code` and the HTTP status only (0 when there was no
 * response), so serializing it never leaks. `detail` (the daemon's one-line message, cut to 300 characters) and
 * `details` (code-specific, such as the current plan of a sync `conflict`) are not enumerable: untrusted text, read
 * on purpose by the screens that show it.
 */
export class FogondError extends Error {
  readonly code: string;
  readonly status: number;
  declare readonly detail: string | undefined;
  declare readonly details: unknown;
  constructor(code: string, status: number, body?: unknown) {
    super(code);
    this.code = code;
    this.status = status;
    const error = (body as { error?: { message?: unknown; details?: unknown } } | null | undefined)
      ?.error;
    const detail = typeof error?.message === "string" ? error.message.slice(0, 300) : undefined;
    Object.defineProperty(this, "detail", { value: detail, enumerable: false });
    Object.defineProperty(this, "details", { value: error?.details, enumerable: false });
  }
}

/** Options of `createClient`. */
export interface ClientOptions {
  provider: ConnectionProvider;
  /** Replaceable in tests. */
  fetch?: typeof fetch;
}

/** A request body: JSON, with the key of the user action so a retry reuses it. */
export interface PostOptions {
  idempotencyKey?: string;
}

/** The client of `fogond`. */
export interface FogondClient {
  /** Calls the provider and checks `GET /v1/health`; the welcome screen calls it until it connects. */
  connect(): Promise<ClientState>;
  /** The current state. */
  state(): ClientState;
  /** Subscribes to state changes; returns the unsubscribe function. */
  subscribe(listener: () => void): () => void;
  /** `GET` of a path made by `buildPath`. */
  get<T>(path: string, init?: { signal?: AbortSignal }): Promise<T>;
  /** `POST` with a JSON body. */
  post<T>(path: string, body: unknown, options?: PostOptions): Promise<T>;
  /** `DELETE` of a path made by `buildPath`. */
  delete<T>(path: string): Promise<T>;
  /** The health of the last successful connect. */
  health(): components["schemas"]["Health"] | undefined;
  /**
   * Opens `GET /v1/events` (the stream loop is its only caller). Resolves with the `200` response, whose body the
   * caller owns. `lastEventId` goes in a header, never in a URL.
   */
  openEvents(options: { lastEventId?: string; signal: AbortSignal }): Promise<Response>;
  /** The stream loop calls it when an open stream ends or fails (not for its own abort): N1 recheck follows. */
  streamDropped(): void;
}

/** The contract's `EventId`. */
const EVENT_ID = /^[0-9a-f]{8}-[0-9]{1,19}$/;

interface Connection {
  url: string;
  token: string;
}

/** Whether `version` is `2.x` with x at least the minimum. */
export function isSupportedContract(version: string): boolean {
  const match = /^(\d+)\.(\d+)\.\d+/.exec(version);
  return (
    match !== null && Number(match[1]) === CONTRACT_MAJOR && Number(match[2]) >= CONTRACT_MIN_MINOR
  );
}

function errorCode(body: unknown, status: number): string {
  const code = (body as { error?: { code?: unknown } } | null)?.error?.code;
  return typeof code === "string" && /^[a-z_]{1,40}$/.test(code) ? code : `http_${status}`;
}

/**
 * Creates the client. The token lives only in this closure: never in storage, the query cache, a URL or an error.
 * After a request fails at the network level, every request waits until the provider answers again (N1).
 */
export function createClient({
  provider,
  fetch: fetchImpl = globalThis.fetch,
}: ClientOptions): FogondClient {
  let connection: Connection | undefined;
  let healthDoc: components["schemas"]["Health"] | undefined;
  let state: ClientState = { kind: "connecting" };
  let reconnecting: Promise<ClientState> | undefined;
  const listeners = new Set<() => void>();

  function setState(next: ClientState): ClientState {
    state = next;
    for (const listener of listeners) {
      listener();
    }
    return next;
  }

  async function send(
    conn: Connection,
    method: string,
    path: string,
    init: RequestInit,
  ): Promise<Response> {
    return fetchImpl(`${conn.url}${path}`, {
      ...init,
      method,
      headers: {
        ...(init.headers as Record<string, string>),
        Authorization: `Bearer ${conn.token}`,
      },
    });
  }

  async function readHealth(conn: Connection): Promise<ClientState> {
    let response: Response;
    try {
      response = await send(conn, "GET", buildPath(["health"]), {});
    } catch {
      connection = undefined;
      return setState({ kind: "not_running", reason: "unreachable" });
    }
    if (!response.ok) {
      connection = undefined;
      return setState({
        kind: "not_running",
        reason: response.status === 401 ? "unauthorized" : "unreachable",
      });
    }
    const health = (await response.json()) as components["schemas"]["Health"];
    if (!isSupportedContract(health.contract_version)) {
      connection = undefined;
      return setState({ kind: "incompatible", contractVersion: health.contract_version });
    }
    healthDoc = health;
    return setState({ kind: "connected", setupMode: health.setup_mode });
  }

  function connect(): Promise<ClientState> {
    reconnecting ??= (async () => {
      connection = undefined;
      try {
        const answer = await provider();
        if (answer.status !== "ok") {
          return setState({ kind: "not_running", reason: answer.reason });
        }
        connection = { url: answer.url, token: answer.token };
        return await readHealth(connection);
      } catch {
        connection = undefined;
        return setState({ kind: "not_running", reason: "provider_failed" });
      } finally {
        reconnecting = undefined;
      }
    })();
    return reconnecting;
  }

  /** The connection to use, waiting for a reconnect that is in flight or needed. */
  async function ready(): Promise<Connection> {
    if (reconnecting !== undefined) {
      await reconnecting;
    } else if (connection === undefined && state.kind !== "incompatible") {
      await connect();
    }
    if (state.kind === "incompatible") {
      throw new FogondError("incompatible", 0);
    }
    if (connection === undefined) {
      throw new FogondError("not_running", 0);
    }
    return connection;
  }

  /** After a failure with no HTTP response nothing is sent until the provider passes again. */
  function connectionLost(): void {
    connection = undefined;
    setState({ kind: "connecting" });
  }

  async function openEvents(options: {
    lastEventId?: string;
    signal: AbortSignal;
  }): Promise<Response> {
    const headers: Record<string, string> = { Accept: "text/event-stream" };
    if (options.lastEventId !== undefined && EVENT_ID.test(options.lastEventId)) {
      headers["Last-Event-ID"] = options.lastEventId;
    }
    let retriedAfter401 = false;
    for (;;) {
      const conn = await ready();
      let response: Response;
      try {
        response = await send(conn, "GET", buildPath(["events"]), {
          headers,
          signal: options.signal,
        });
      } catch (error) {
        if (
          options.signal.aborted ||
          (error instanceof DOMException && error.name === "AbortError")
        ) {
          throw new FogondError("aborted", 0);
        }
        connectionLost();
        throw new FogondError("network_error", 0);
      }
      if (response.status === 401) {
        await response.body?.cancel().catch(() => undefined);
        connection = undefined;
        if (retriedAfter401) {
          setState({ kind: "not_running", reason: "unauthorized" });
          throw new FogondError("unauthorized", 401);
        }
        retriedAfter401 = true;
        continue;
      }
      if (response.status === 200) {
        return response;
      }
      const text = await response.text().catch(() => "");
      throw new FogondError(errorCode(safeJson(text), response.status), response.status);
    }
  }

  async function request<T>(method: string, path: string, init: RequestInit): Promise<T> {
    let retriedAfter401 = false;
    for (;;) {
      const conn = await ready();
      let response: Response;
      try {
        response = await send(conn, method, path, init);
      } catch (error) {
        if (error instanceof DOMException && error.name === "AbortError") {
          throw new FogondError("aborted", 0);
        }
        connectionLost();
        throw new FogondError("network_error", 0);
      }
      if (response.status === 401) {
        connection = undefined;
        if (retriedAfter401) {
          setState({ kind: "not_running", reason: "unauthorized" });
          throw new FogondError("unauthorized", 401);
        }
        retriedAfter401 = true;
        continue;
      }
      const text = await response.text();
      const body: unknown = text === "" ? undefined : safeJson(text);
      if (!response.ok) {
        throw new FogondError(errorCode(body, response.status), response.status, body);
      }
      return body as T;
    }
  }

  return {
    connect,
    state: () => state,
    health: () => healthDoc,
    openEvents,
    streamDropped: connectionLost,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    get: (path, init) => request("GET", path, { signal: init?.signal }),
    delete: (path) => request("DELETE", path, {}),
    post: (path, body, options) =>
      request("POST", path, {
        headers: {
          "Content-Type": "application/json",
          "Idempotency-Key": options?.idempotencyKey ?? crypto.randomUUID(),
        },
        body: JSON.stringify(body),
      }),
  };
}

function safeJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}
